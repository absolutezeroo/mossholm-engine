// The packed terrain vertex (ADR 0022 amendment of 2026-12-21), unpacked for the terrain's
// vertex shader (`terrain.wesl`; a shader pack's own passes, ADR 0044, would import it too). Mirrors `game_client::terrain::vertex` (`TerrainVertex::pack`), checked by its tests:
//
// - word 0: x, y, z in sixteenths of a block (10 bits each), then the ambient occlusion (2 bits);
// - word 1: the face (3 bits, `Face`'s index), the face flags (5 bits), the texture's
//   layer number (12 bits), the tint's number (12 bits, in `tints`). Face 6 is a top whose texture runs
//   along a flow: its occlusion bits are the flow's sixteenths of a turn;
// - word 2: red, green, blue block light and sky light, a byte each.
//
// A mesh no block light reaches has lighter vertices of two words (ADR 0090,
// `game_client::terrain::vertex::looks`): word 0 as above; word 1 the number of its look (16 bits),
// which is the word 1 above in a table, then the sky light (8 bits). `full_words` gives the three.
//
// Face 7 is a box drawn away from its position (a look with an `offset`): its occlusion bits are
// its face's low two bits, and word 2 holds four light levels (4 bits each), the distances along
// x, y and z in sixteenths of a block (5 bits each, 16 added), then its face's third bit. No
// distance along x (0): a look turned about the middle of its cell by less than a quarter turn,
// the distance along y being the turn (2 bits), then whether the vertex is on its cell's far side
// along x, and along z.
//
// One (`PART`) along x: a corner of a moving part (ADR 0059, `game_client::terrain::vertex::part`).
// Word 0 holds its cell (5 bits an axis), its box' number (12 bits) and the axes along which the
// corner is on the box' far side (a bit each), and the fields of y and z together how the part is
// held (`part_corner`; `terrain.wesl` puts it in place).

//
// Two (`MODEL`) along x: a corner of a free model (ADR 0076, `game_client::terrain::vertex::model`).
// Word 0 holds its cell (5 bits an axis) and its corner's number (15 bits), the flags' quarter
// turns those of the look about the middle of its cell, and the fields of y and z with the next
// bit, then the top bits of word 0, how far it is moved (`model_vertex`; `terrain.wesl` puts it in
// place).

import game_client::terrain::block_uv::{
    FLAG_FLOWING, FLAG_FLOW_FINE_SHIFT, FLAG_OVERLAY, FLAG_TINTED, FLAG_TURNS_SHIFT,
};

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
const TURNED: u32 = 0u;
const TURNED_FAR_X_SHIFT: u32 = 2u;
const TURNED_FAR_Z_SHIFT: u32 = 3u;
// `game_client::terrain::vertex::looks`' (checked by a test).
const LOOK_BITS: u32 = 16u;
const LIGHT_SKY_SHIFT: u32 = 16u;
const FULL_SKY_SHIFT: u32 = 24u;
// `game_client::terrain::vertex::part`'s (checked by a test).
const PART: u32 = 1u;
const PART_CELL_BITS: u32 = 5u;
const PART_BOX_SHIFT: u32 = 15u;
const PART_CORNER_SHIFT: u32 = 27u;
const PART_HELD_SHIFT: u32 = 21u;
const PART_HELD_BITS: u32 = 10u;
// `game_client::terrain::vertex::model`'s (checked by a test).
const MODEL: u32 = 2u;
const MODEL_CORNER_SHIFT: u32 = 15u;
const MODEL_CORNER_BITS: u32 = 15u;
const MODEL_BY_SHIFT: u32 = 21u;
const MODEL_BY_LOW_BITS: u32 = 11u;
const MODEL_BY_PLACES: u32 = 17u;
const MODEL_FARTHEST: f32 = 8.0;

// Everything a terrain vertex carries, as the shaders use it.
struct TerrainVertexData {
    // Chunk-local position, in blocks.
    position: vec3<f32>,
    // Outward, as drawn; `face`: the face its look would be in its place, by `Face`'s index.
    normal: vec3<f32>,
    face: u32,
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

// The cell along `normal`, an axis, of a still face that looks that way with a corner at `position`:
// the one it bounds from inside, its plane being taken to a sixteenth (`face_block`'s rule). The
// same for every corner of a quad, also of a surface that leans: it never touches its cell's
// bottom (`game_voxel`'s `LOWEST`).
fn cell_along(position: vec3<f32>, normal: vec3<f32>) -> f32 {
    let plane = round(dot(position, abs(normal)) * 16.0) / 16.0;
    return select(floor(plane), ceil(plane) - 1.0, dot(normal, vec3<f32>(1.0)) > 0.0);
}

// Where a fragment of a still face is, from its tiling coordinates, which are its place along
// the face's texture axes, and `cell_along`: the middle of that cell along the face's normal.
fn still_place(face: u32, uv: vec2<f32>, along: f32) -> vec3<f32> {
    let axes = face_axes(face);
    return axes[1] * uv.x + axes[2] * uv.y + abs(axes[0]) * (along + 0.5);
}

// A look's turn about the vertical, counter-clockwise seen from above: its cosine and its sine,
// from two sixteenths of a turn back on (`game_voxel::FINE_TURNS`, checked by a test).
fn fine_turn(turn: u32) -> vec2<f32> {
    let turns = array(
        vec2<f32>(0.7071068, -0.7071068),
        vec2<f32>(0.9238795, -0.3826834),
        vec2<f32>(1.0000000, 0.0000000),
        vec2<f32>(0.9238795, 0.3826834),
    );
    return turns[turn];
}

// `p` turned about the vertical by `by` (`fine_turn`).
fn turned_about_y(p: vec3<f32>, by: vec2<f32>) -> vec3<f32> {
    return vec3<f32>(p.x * by.x + p.z * by.y, p.y, p.z * by.x - p.x * by.y);
}

// The number of a lighter vertex' look, and the three words of the full one, once `look` is found.
fn look_number(light: vec2<u32>) -> u32 {
    return light.y & ((1u << LOOK_BITS) - 1u);
}

fn full_words(light: vec2<u32>, look: u32) -> vec3<u32> {
    let sky = (light.y >> LIGHT_SKY_SHIFT) & 0xffu;
    return vec3<u32>(light.x, look, sky << FULL_SKY_SHIFT);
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
    out.face = face;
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
        let fields = distances & vec3<u32>((1u << MOVED_BITS) - 1u);
        if (fields.x == PART || fields.x == MODEL) {
            // Its place is `part_corner`'s or `model_vertex`'s.
            out.position = vec3<f32>(0.0);
        } else if (fields.x == TURNED) {
            let by = fine_turn(fields.y & ((1u << TURNED_FAR_X_SHIFT) - 1u));
            let far = vec3<u32>(fields.y >> TURNED_FAR_X_SHIFT, 0u, fields.y >> TURNED_FAR_Z_SHIFT)
                & vec3<u32>(1u);
            // The middle of its cell, at the vertex's own height.
            let cell = floor(out.position) - vec3<f32>(far);
            let middle = vec3<f32>(cell.x + 0.5, out.position.y, cell.z + 0.5);
            let still = out.position - middle;
            out.moved = turned_about_y(still, by) - still;
            out.normal = turned_about_y(out.normal, by);
        } else {
            out.moved = (vec3<f32>(fields) - MOVED_BIAS) / 16.0;
        }
    }
    return out;
}

// Whether a vertex is a corner of a moving part.
fn is_part(packed: vec3<u32>) -> bool {
    return (packed.y & 7u) == MOVED
        && ((packed.z >> MOVED_SHIFT) & ((1u << MOVED_BITS) - 1u)) == PART;
}

// A corner of a moving part.
struct PartCorner {
    // Its cell's corner in the chunk, in blocks.
    cell: vec3<f32>,
    // The number of its box.
    number: u32,
    // 1 along each axis it is on the box' far side of, else 0.
    far_side: vec3<f32>,
    // How its part is held: its block's phase, or past the phases the slot of a part on its way.
    held: u32,
    // Its face's texture axes, right and up: their cross product is the face's normal.
    right: vec3<f32>,
    up: vec3<f32>,
};

fn part_corner(packed: vec3<u32>) -> PartCorner {
    var out: PartCorner;
    let axes = vec3<u32>(0u, 1u, 2u);
    let cell = vec3<u32>(packed.x) >> (axes * PART_CELL_BITS);
    out.cell = vec3<f32>(cell & vec3<u32>((1u << PART_CELL_BITS) - 1u));
    out.number =
        (packed.x >> PART_BOX_SHIFT) & ((1u << (PART_CORNER_SHIFT - PART_BOX_SHIFT)) - 1u);
    out.far_side = vec3<f32>((vec3<u32>(packed.x) >> (axes + PART_CORNER_SHIFT)) & vec3<u32>(1u));
    out.held = (packed.z >> PART_HELD_SHIFT) & ((1u << PART_HELD_BITS) - 1u);
    let of_face = face_axes((packed.x >> AO_SHIFT) | ((packed.z >> MOVED_FACE_SHIFT) << 2u));
    out.right = of_face[1];
    out.up = -of_face[2];
    return out;
}

// Whether a vertex is a corner of a free model.
fn is_model(packed: vec3<u32>) -> bool {
    return (packed.y & 7u) == MOVED
        && ((packed.z >> MOVED_SHIFT) & ((1u << MOVED_BITS) - 1u)) == MODEL;
}

// A corner of a free model.
struct ModelVertex {
    // Its cell's corner in the chunk, in blocks.
    cell: vec3<f32>,
    // Its place in the table of corners.
    corner: u32,
    // How the look is turned about the middle of its cell, and then moved, in blocks.
    quarter_turns: u32,
    by: vec3<f32>,
    // Its face's flags: `TINTED`, `OVERLAY`.
    flags: u32,
};

fn model_vertex(packed: vec3<u32>) -> ModelVertex {
    var out: ModelVertex;
    let cell = vec3<u32>(packed.x) >> (vec3<u32>(0u, 1u, 2u) * PART_CELL_BITS);
    out.cell = vec3<f32>(cell & vec3<u32>((1u << PART_CELL_BITS) - 1u));
    out.corner = (packed.x >> MODEL_CORNER_SHIFT) & ((1u << MODEL_CORNER_BITS) - 1u);
    let flags = packed.y >> FLAGS_SHIFT;
    out.flags = flags & (FLAG_TINTED | FLAG_OVERLAY);
    out.quarter_turns = (flags >> FLAG_TURNS_SHIFT) & 3u;
    let by = (packed.z >> MODEL_BY_SHIFT) | ((packed.x >> AO_SHIFT) << MODEL_BY_LOW_BITS);
    let places = vec3<u32>(by, by / MODEL_BY_PLACES, by / (MODEL_BY_PLACES * MODEL_BY_PLACES))
        % vec3<u32>(MODEL_BY_PLACES);
    out.by = (vec3<f32>(places) - MODEL_FARTHEST) / 16.0;
    return out;
}

// `v`, from the middle of a cell, turned about the vertical by quarters, counter-clockwise seen
// from above.
fn quarter_turned(v: vec3<f32>, quarter_turns: u32) -> vec3<f32> {
    let once = select(v, vec3<f32>(v.z, v.y, -v.x), (quarter_turns & 1u) != 0u);
    return select(once, vec3<f32>(-once.x, once.y, -once.z), quarter_turns >= 2u);
}

// A tint as sRGB, 0 to 1, from the table's low three bytes.
fn tint_srgb(packed: u32) -> vec3<f32> {
    return unpack4x8unorm(packed).rgb;
}
