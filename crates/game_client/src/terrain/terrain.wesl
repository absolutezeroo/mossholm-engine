// Terrain shader (ADR 0022): the block texture array, lit by the shading shared with the
// characters (`game_client::shading::lighting`, ADR 0044), and the fog of the sky's colour
// (ADR 0080). Skeleton:
// Bevy 0.20.1 `assets/shaders/extended_material.wesl` (forward path only: the client does not
// use the deferred renderer).
//
// Vertex data (ADR 0022 amendment of 2026-12-21): one packed `Uint32x3`, 12 bytes
// (`game_client::terrain::vertex`), unpacked by `vertex.wesl`; or two words, 8 bytes, that lead to
// the same three (ADR 0090, `LIGHT_VERTEX`), for a mesh no block light reaches. What a card spends on the
// terrain is its vertices, and on each mostly the numbers it hands on: the vertex shader below hands
// the fragment 14, what is one for a whole face packed in a few words (`Look`), and the fragment
// finds the rest again:
// - `uv`: tiling coordinates in blocks, wrapped by the `Repeat` sampler, never rotated by the
//   mesher (image right x image down, `FACES` in `game_voxel/src/appearance/axes.rs`);
// - `place`: the position in the world, and the ambient occlusion level, 0 (fully occluded) to
//   1 (open), turned into light by `shade_lit`'s AO curve (`ShadingSettings::ao_min`,
//   `ao_exponent`);
// - `light`: the smooth voxel light (ADR 0042);
// - `look`: its layer's number is looked up in `texture_frames` for the image to show (an
//   animated texture's changes with time), an overlaid layer (flag `OVERLAY`) carrying its
//   overlay's mask in alpha; its tint is converted to linear light here; its face and its cell
//   along it give, with the `uv`, where the fragment would be were the look in its place (an
//   `offset`, a fine turn, a moving part): what the block and the texture's turns are found from
//   (`Standing`).
//
// The far view's variant (ADR 0046, `FAR_VIEW`, `game_client::terrain::far`): the same vertex
// data on scaled tile meshes (one local unit = one sample of 2^level blocks, so a texture repeats
// once a sample and its far mips give the block's average colour; random rotation is cleared by
// the far mesher, whose world-position block would be a sample's corner). Its fragment discards
// where the drawn mask says full chunks are drawn.

import bevy_pbr::render::{
    mesh_functions,
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::alpha_discard,
    pbr_types::{
        STANDARD_MATERIAL_FLAGS_ALPHA_MODE_OPAQUE,
        STANDARD_MATERIAL_FLAGS_ALPHA_MODE_RESERVED_BITS,
    },
    forward_io::{VertexOutput, FragmentOutput},
    view_transformations::position_world_to_clip,
};
import bevy_render::color_operations::srgb_to_linear;
import game_client::shading::frame_light::FrameLight;
import game_client::shading::lighting::{ShadingLook, shade_lit, with_fog};
import game_client::shading::lighting::{brightened, light_curve};
import game_client::terrain::block_uv::{
    FLAG_FLOWING, FLAG_OVERLAY, FLAG_SEEN_THROUGH, FLAG_TINTED, block_hash, face_block, face_turns,
    flow_turn, texture_down, texture_right, turn,
};
import game_client::terrain::vertex::{
    TerrainVertexData, cell_along, face_axes, full_words, is_model, is_part, look_number,
    model_vertex, part_corner, quarter_turned, still_place, tint_srgb, unpack_vertex,
};

@group(constants::MATERIAL_BIND_GROUP) @binding(100)
var block_textures: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(101)
var block_sampler: sampler;
// `game_client::shading::lighting::ShadingLook`, at `SHADING_LOOK_BINDING` (checked by a test there).
@group(constants::MATERIAL_BIND_GROUP) @binding(110)
var<uniform> shading_look: ShadingLook;

// `game_client::shading::frame_light::FrameLight`, at `FRAME_LIGHT_BINDING` (checked by a test).
@group(constants::MATERIAL_BIND_GROUP) @binding(111)
var<storage, read> frame_light: FrameLight;

// Every tint by number, sRGB bytes (`game_client::terrain::vertex::BlockTints`, at
// `TINTS_BINDING`, checked by a test), then every look of the lighter vertices, by number, from
// `LOOKS_FIRST` (`game_client::terrain::vertex::looks`, checked by a test).
@group(constants::MATERIAL_BIND_GROUP) @binding(112)
var<storage, read> tints: array<u32>;
const LOOKS_FIRST: u32 = 4096u;

// The far view's drawn mask (`game_client::terrain::far::mask::DrawnMask`, at
// `DRAWN_MASK_BINDING`, checked by a test): the chunk columns around the camera that hold full
// chunk meshes. Bound by every terrain material, read only by the far variant.
struct DrawnMask {
    // The square's first chunk column.
    origin_x: i32,
    origin_z: i32,
    // Columns along a side; 0: no mask.
    side: u32,
    unused: u32,
    // Column (dx, dz) from the first at bit dx + side * dz.
    bits: array<u32>,
};

@group(constants::MATERIAL_BIND_GROUP) @binding(113)
var<storage, read> drawn_mask: DrawnMask;

// What each layer number shows now (`game_client::block_textures::animation`, at
// `FRAMES_BINDING`, its layout there, checked by a test): a row per number, then the animations'
// time slots.
@group(constants::MATERIAL_BIND_GROUP) @binding(114)
var<storage, read> texture_frames: array<vec4<u32>>;

// A box of a moving part (ADR 0059, `game_client::terrain::moving::table`, at `BOXES_BINDING`,
// checked by a test), in blocks.
struct MovingBox {
    // Its lowest corner, and the first row of its pose.
    low: vec4<f32>,
    // Its highest corner, and how many rows its pose has: one, or one a phase.
    high: vec4<f32>,
    // How far from it its textures are taken, and 1 when its faces are all as bright as one that
    // looks up.
    painted: vec4<f32>,
};

@group(constants::MATERIAL_BIND_GROUP) @binding(115)
var<storage, read> moving_boxes: array<MovingBox>;

// Where a pose puts what it holds now: the rows of an affine matrix, about its cell's corner.
struct MovingPose {
    x: vec4<f32>,
    y: vec4<f32>,
    z: vec4<f32>,
};

// The looks' poses, then a row for each part on its way from a state to another (`POSES_BINDING`).
@group(constants::MATERIAL_BIND_GROUP) @binding(116)
var<storage, read> moving_poses: array<MovingPose>;

// Every corner of the free models (ADR 0076, `game_client::terrain::models::table`, at
// `CORNERS_BINDING`, its layout there, checked by a test).
@group(constants::MATERIAL_BIND_GROUP) @binding(117)
var<storage, read> model_corners: array<vec4<u32>>;

// `game_voxel`'s units (checked by a test).
const MODEL_UNITS: f32 = 256.0;
const MODEL_NORMAL_UNITS: f32 = 16384.0;

// `game_voxel::MOVING_PHASES` and `moving::table::LOOK_ROWS` (checked by a test).
const MOVING_PHASES: u32 = 16u;
const MOVING_LOOK_ROWS: u32 = 2048u;

// In a layer row's slot count: each block is ahead by its own share of the animation.
const FRAMES_SCATTERED: u32 = 0x80000000u;
// The slots are tiles, one a block (`animation::RANDOM`, `animation::REPEAT`).
const FRAMES_RANDOM: u32 = 0x40000000u;
const FRAMES_REPEAT: u32 = 0x20000000u;
// The holes of its texture, among the opaque faces, are closed ones (`animation::HOLES`).
const FRAMES_HOLES: u32 = 0x10000000u;
const FRAMES_SLOTS: u32 = 0xfffffffu;
// An image's word: the image in the low bits, its glow above them (0: none), and whether the
// glow takes the block's tint (`animation::with_glow`).
const IMAGE_BITS: u32 = 0xffffu;
const TINTED_GLOW: u32 = 0x80000000u;

// The glow of an image's word at `uv`, its colour multiplied by its alpha: nothing without one.
fn glow_at(word: u32, uv: vec2<f32>, ddx: vec2<f32>, ddy: vec2<f32>, tint: vec3<f32>) -> vec4<f32> {
    let image = (word & ~TINTED_GLOW) >> 16u;
    if (image == 0u) {
        return vec4<f32>(0.0);
    }
    let glow = textureSampleGrad(block_textures, block_sampler, uv, image, ddx, ddy);
    let colour = select(glow.rgb, glow.rgb * tint, (word & TINTED_GLOW) != 0u);
    return vec4<f32>(colour * glow.a, glow.a);
}

// `game_voxel::CHUNK_SIZE`, in blocks (checked by a test).
const CHUNK_SIZE: f32 = 32.0;
// How far inside its face a far fragment's column is read, in blocks
// (`game_client::terrain::far::mask::FRAGMENT_INSET`, checked by a test): a side face on a
// column's border belongs to the column its sample stands in.
const FAR_FRAGMENT_INSET: f32 = 0.25;

// Whether the far fragment at `world` on a face of outward normal `normal` lies in a chunk
// column drawn with full chunks (`DrawnMask::is_drawn`).
fn drawn_by_chunks(world: vec3<f32>, normal: vec3<f32>) -> bool {
    let inside = world - normal * FAR_FRAGMENT_INSET;
    let column = vec2<i32>(floor(inside.xz / CHUNK_SIZE));
    let d = column - vec2<i32>(drawn_mask.origin_x, drawn_mask.origin_z);
    let side = i32(drawn_mask.side);
    if (d.x < 0 || d.y < 0 || d.x >= side || d.y >= side) {
        return false;
    }
    let index = u32(d.x + side * d.y);
    return (drawn_mask.bits[index >> 5u] & (1u << (index & 31u))) != 0u;
}

// The terrain's vertex input: the packed vertex at `vertex::TERRAIN_VERTEX_LOCATION` (0,
// checked by a test), or the lighter one in its place.
struct TerrainVertex {
    @builtin(instance_index) instance_index: u32,
    @if(!LIGHT_VERTEX)
    @location(0) packed: vec3<u32>,
    @if(LIGHT_VERTEX)
    @location(0) light: vec2<u32>,
};

// The three words of a vertex.
@if(!LIGHT_VERTEX)
fn words_of(vertex: TerrainVertex) -> vec3<u32> {
    return vertex.packed;
}

@if(LIGHT_VERTEX)
fn words_of(vertex: TerrainVertex) -> vec3<u32> {
    return full_words(vertex.light, tints[LOOKS_FIRST + look_number(vertex.light)]);
}

// What the fragment receives. Each number here costs the card at every vertex of the land.
struct TerrainVaryings {
    @builtin(position) position: vec4<f32>,
    // The position in the world, then the ambient occlusion level.
    @location(0) place: vec4<f32>,
    @location(1) light: vec4<f32>,
    @location(2) uv: vec2<f32>,
    // A `Look` (`packed_look`), then the instance.
    @location(3) @interpolate(flat) look: vec4<u32>,
};

// What is one for a whole face.
struct Look {
    layer: u32,
    flags: u32,
    // The face it is in its place, by `Face`'s index, and its cell along it.
    face: u32,
    along: f32,
    // As in the table of tints.
    tint: u32,
    // Outward, in the world, as drawn.
    normal: vec3<f32>,
};

const LOOK_FLAGS_SHIFT: u32 = 12u;
const LOOK_FLAGS_BITS: u32 = 8u;
const LOOK_FACE_SHIFT: u32 = 20u;
// The steps of a signed byte from 0 to 1.
const SNORM_STEPS: f32 = 127.0;

// An axis is exact in the signed bytes of its normal, and so is a cell of a chunk.
fn packed_look(look: Look) -> vec3<u32> {
    return vec3<u32>(
        look.layer | (look.flags << LOOK_FLAGS_SHIFT) | (look.face << LOOK_FACE_SHIFT),
        look.tint,
        pack4x8snorm(vec4<f32>(look.normal, look.along / SNORM_STEPS)),
    );
}

fn unpacked_look(words: vec3<u32>) -> Look {
    let signed = unpack4x8snorm(words.z);
    var look: Look;
    look.layer = words.x & ((1u << LOOK_FLAGS_SHIFT) - 1u);
    look.flags = (words.x >> LOOK_FLAGS_SHIFT) & ((1u << LOOK_FLAGS_BITS) - 1u);
    look.face = words.x >> LOOK_FACE_SHIFT;
    look.along = round(signed.w * SNORM_STEPS);
    look.tint = words.y;
    look.normal = normalize(signed.xyz);
    return look;
}

// `v`, a direction, as `pose` turns and scales it.
fn posed(pose: MovingPose, v: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(dot(pose.x.xyz, v), dot(pose.y.xyz, v), dot(pose.z.xyz, v));
}

// The vertex of a moving part, put in place by how its part is held now; what it is painted with
// is taken where it stands still.
fn place_part(packed: vec3<u32>, unpacked: TerrainVertexData) -> TerrainVertexData {
    var out = unpacked;
    let corner = part_corner(packed);
    let shape = moving_boxes[corner.number];
    let first = u32(shape.low.w);
    let count = max(u32(shape.high.w), 1u);
    let row_of_its_look = first + corner.held % count;
    // Meaningless below the phases, and not taken then.
    let row_of_its_own = MOVING_LOOK_ROWS + corner.held - MOVING_PHASES;
    let pose = moving_poses[select(
        row_of_its_look,
        row_of_its_own,
        corner.held >= MOVING_PHASES,
    )];
    let still = mix(shape.low.xyz, shape.high.xyz, corner.far_side);
    let painted = still + shape.painted.xyz;
    out.position = corner.cell + painted;
    out.moved = posed(pose, still) + vec3<f32>(pose.x.w, pose.y.w, pose.z.w) - painted;
    out.uv = vec2<f32>(dot(out.position, corner.right), -dot(out.position, corner.up));
    // Right for any scale. A part shrunk to nothing keeps its face's own: it is not seen.
    let across = cross(posed(pose, corner.right), posed(pose, corner.up));
    let size = length(across);
    if (size > 1e-9) {
        out.normal = across / size;
    }
    if (shape.painted.w > 0.5) {
        out.normal = vec3<f32>(0.0, 1.0, 0.0);
    }
    return out;
}

// The two signed numbers of 16 bits of a word, the low one first.
fn signed_halves(word: u32) -> vec2<f32> {
    let bits = bitcast<i32>(word);
    return vec2<f32>(f32((bits << 16u) >> 16u), f32(bits >> 16u));
}

// `Face::PosY`'s index: its texture axes are x and z.
const TOP: u32 = 3u;

// The vertex of a free model, put in its cell (`game_client::terrain::models::drawn_at`).
fn place_model(packed: vec3<u32>, unpacked: TerrainVertexData) -> TerrainVertexData {
    var out = unpacked;
    let vertex = model_vertex(packed);
    let entry = model_corners[vertex.corner];
    let xy = signed_halves(entry.x);
    let zu = signed_halves(entry.y);
    let vn = signed_halves(entry.z);
    let still = vec3<f32>(xy, zu.x) / MODEL_UNITS;
    let turned = quarter_turned(still - 0.5, vertex.quarter_turns) + 0.5;
    out.flags = vertex.flags;
    // As a fragment of a sheet lying in the cell would be: what is chosen by the block's position
    // is, wherever the corner stands. The whole blocks the cell adds to the image's coordinates
    // are the same to the `Repeat` sampler.
    out.uv = vec2<f32>(zu.y, vn.x) / MODEL_UNITS + vertex.cell.xz;
    out.position = vec3<f32>(out.uv.x, vertex.cell.y + 0.5, out.uv.y);
    out.face = TOP;
    out.moved = vertex.cell + turned + vertex.by - out.position;
    let normal = vec3<f32>(vn.y, signed_halves(entry.w)) / MODEL_NORMAL_UNITS;
    out.normal = quarter_turned(normal, vertex.quarter_turns);
    return out;
}

// Bevy 0.20.1's mesh vertex shader (`bevy_pbr` `render/mesh.wesl`) for a packed chunk vertex.
@vertex
fn vertex(vertex: TerrainVertex) -> TerrainVaryings {
    var out: TerrainVaryings;
    let packed = words_of(vertex);
    var data = unpack_vertex(packed);
    // Neither is ever in a mesh of lighter vertices.
    @if(!LIGHT_VERTEX)
    if (is_part(packed)) {
        data = place_part(packed, data);
    } else if (is_model(packed)) {
        data = place_model(packed, data);
    }
    let world_from_local = mesh_functions::get_world_from_local(vertex.instance_index);
    let world_position = mesh_functions::mesh_position_local_to_world(
        world_from_local,
        vec4<f32>(data.position + data.moved, 1.0),
    ).xyz;
    out.position = position_world_to_clip(world_position);
    out.place = vec4<f32>(world_position, data.ao);
    out.light = data.light;
    out.uv = data.uv;
    var look: Look;
    look.layer = data.layer;
    look.flags = data.flags;
    look.face = data.face;
    look.along = cell_along(data.position, face_axes(data.face)[0]);
    look.tint = tints[data.tint];
    look.normal = mesh_functions::mesh_normal_local_to_world(data.normal, vertex.instance_index);
    out.look = vec4<u32>(packed_look(look), vertex.instance_index);
    return out;
}

// Bevy's `VertexOutput` from the terrain's, for `pbr_input_from_standard_material`: the
// position and the normal (a packed chunk mesh gives Bevy no UV or colour attribute, so the
// pipeline defines none: the fragment reads the terrain's own varyings).
fn bevy_varyings(varyings: TerrainVaryings, look: Look) -> VertexOutput {
    var out: VertexOutput;
    out.position = varyings.position;
    out.world_position = vec4<f32>(varyings.place.xyz, 1.0);
    out.world_normal = look.normal;
    @if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = varyings.look.w;
    return out;
}

// Where a fragment and its face would be in the world were the look in its place.
struct Standing {
    place: vec3<f32>,
    normal: vec3<f32>,
};

fn standing(varyings: TerrainVaryings, look: Look) -> Standing {
    var out: Standing;
    // Every look of the far view is in its place, on samples of several blocks.
    @if(FAR_VIEW)
    out.place = varyings.place.xyz;
    @if(FAR_VIEW)
    out.normal = look.normal;
    @if(!FAR_VIEW)
    out.place = mesh_functions::mesh_position_local_to_world(
        mesh_functions::get_world_from_local(varyings.look.w),
        vec4<f32>(still_place(look.face, varyings.uv, look.along), 1.0),
    ).xyz;
    @if(!FAR_VIEW)
    out.normal = mesh_functions::mesh_normal_local_to_world(
        face_axes(look.face)[0],
        varyings.look.w,
    );
    return out;
}

// `game_voxel::SeenBottom` (checked by a test).
const BOTTOM_TINT_SHIFT: u32 = 12u;
const BOTTOM_TINT_BITS: u32 = 5u;
const BOTTOM_SKY_SHIFT: u32 = 27u;
const BOTTOM_KNOWN: u32 = 0x80000000u;

// The colour of what is seen through a far fluid, `bits` telling it, in the light it gets there.
// It is drawn where the fluid is: from this far, what the depth would move is not seen.
@if(FAR_VIEW)
fn far_bottom(bits: u32, uv: vec2<f32>, ddx: vec2<f32>, ddy: vec2<f32>) -> vec3<f32> {
    if (bits & BOTTOM_KNOWN) == 0u {
        return vec3<f32>(shading_look.far_bottom);
    }
    let image = texture_frames[bits & ((1u << BOTTOM_TINT_SHIFT) - 1u)].x & IMAGE_BITS;
    let painted = textureSampleGrad(block_textures, block_sampler, uv, image, ddx, ddy).rgb;
    let channels = vec3<u32>(0u, BOTTOM_TINT_BITS, 2u * BOTTOM_TINT_BITS) + BOTTOM_TINT_SHIFT;
    let most = (1u << BOTTOM_TINT_BITS) - 1u;
    let tint = vec3<f32>((vec3<u32>(bits) >> channels) & vec3<u32>(most)) / f32(most);
    let sky = light_curve(vec4<f32>(f32((bits >> BOTTOM_SKY_SHIFT) & 15u) / 15.0)).a;
    let light = brightened(vec3<f32>(max(sky, shading_look.darkness)), shading_look);
    return painted * srgb_to_linear(tint) * light;
}

// How much of a chunk's colour its heat hides.
const HEAT_SHARE: f32 = 0.65;

// The colour of a chunk by its share of the most triangles, which its tag says in 254 steps from
// 1 (`game_client::debug::triangles::heat_level`): blue, green, yellow, then red. Grey: no tag.
@if(TRIANGLE_HEAT)
fn heat_colour(tag: u32) -> vec3<f32> {
    if (tag == 0u) {
        return vec3<f32>(0.3);
    }
    let along = 3.0 * f32(tag - 1u) / 254.0;
    let low = mix(vec3<f32>(0.0, 0.1, 1.0), vec3<f32>(0.0, 0.7, 0.05), saturate(along));
    let middle = mix(low, vec3<f32>(1.0, 0.7, 0.0), saturate(along - 1.0));
    return mix(middle, vec3<f32>(1.0, 0.0, 0.0), saturate(along - 2.0));
}

@fragment
fn fragment(
    varyings: TerrainVaryings,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    let face = unpacked_look(varyings.look.xyz);
    let in = bevy_varyings(varyings, face);
    var pbr_input = pbr_input_from_standard_material(in, is_front);

    let layer = face.layer;
    var flags = face.flags;
    // The far view turns nothing at random: the bit says something else there.
    @if(FAR_VIEW)
    flags &= ~FLAG_SEEN_THROUGH;

    // Derivatives of the continuous tiling UV, in uniform control flow as `dpdx` requires.
    // The turned UV below jumps at block edges (and in the helper lanes past a quad's edge),
    // so implicit derivatives would pick a far too coarse mip there: sample with these
    // instead, turned like the UV, which selects the same mip as the unturned texture.
    let ddx = flow_turn(dpdx(varyings.uv), flags);
    let ddy = flow_turn(dpdy(varyings.uv), flags);

    // The far variant: nothing where full chunks are drawn. After the derivatives, which need
    // uniform control flow.
    @if(FAR_VIEW)
    if (drawn_by_chunks(in.world_position.xyz, in.world_normal)) {
        discard;
    }

    // Rotation: turn the texture inside its block cell by the face's fixed quarter turns (an
    // oriented block, `FLAG_TURNS_SHIFT`) plus, with `FLAG_RANDOM_ROTATION`, the block's
    // random ones. A face with no turn keeps its UV (`turns` = 0 turns nothing).
    let in_block = fract(varyings.uv);
    let still = standing(varyings, face);
    let turns = face_turns(still.place, still.normal, in_block, flags);
    let rotating = turns != 0u;
    var uv = select(varyings.uv, turn(in_block - 0.5, turns) + 0.5, rotating);
    // A flow turns the whole texture, not each block's: cells flowing one way join up.
    if ((flags & FLAG_FLOWING) != 0u) {
        uv = turn(flow_turn(varyings.uv, flags), turns);
    }

    // The image to show, and the one it fades into.
    let look = texture_frames[layer];
    var image = look.x;
    var next = look.x;
    var fade = 0.0;
    let slots = look.z & FRAMES_SLOTS;
    if ((look.z & (FRAMES_RANDOM | FRAMES_REPEAT)) != 0u) {
        // One of the texture's tiles, by the block's position.
        let n = vec3<i32>(round(still.normal));
        let block = face_block(still.place, n, in_block);
        var tile = block_hash(block) % max(slots, 1u);
        if ((look.z & FRAMES_REPEAT) != 0u) {
            let width = i32(look.w);
            let size = vec2<i32>(width, i32(slots) / width);
            let at = vec2<i32>(dot(block, texture_right(n)), dot(block, texture_down(n)));
            let inside = ((at % size) + size) % size;
            tile = u32(inside.x + inside.y * width);
        }
        image = texture_frames[look.y + tile].x;
    } else if (slots != 0u) {
        let position = bitcast<f32>(look.w);
        var slot = u32(position);
        if ((look.z & FRAMES_SCATTERED) != 0u) {
            let block = face_block(still.place, vec3<i32>(round(still.normal)), in_block);
            slot += block_hash(block) & 0xffffu;
        }
        let row = texture_frames[look.y + slot % slots];
        image = row.x;
        next = row.y;
        fade = mix(bitcast<f32>(row.z), bitcast<f32>(row.w), fract(position));
    }

    let ddx_turned = turn(ddx, turns);
    let ddy_turned = turn(ddy, turns);
    var albedo =
        textureSampleGrad(block_textures, block_sampler, uv, image & IMAGE_BITS, ddx_turned,
            ddy_turned);
    if (fade > 0.0) {
        let after =
            textureSampleGrad(block_textures, block_sampler, uv, next & IMAGE_BITS, ddx_turned,
                ddy_turned);
        albedo = mix(albedo, after, fade);
    }
    // The tint arrives as its exact sRGB bytes: Bevy's conversion, the formula of
    // `Color::to_linear` that the client applied on the CPU before P6.
    let tint = srgb_to_linear(tint_srgb(face.tint));
    if (flags & FLAG_OVERLAY) != 0u {
        // Mask 1 on the overlay (tinted), 0 on the base (untinted), fractional in the mips.
        albedo = vec4(albedo.rgb * mix(vec3(1.0), tint, albedo.a), 1.0);
    } else if (flags & FLAG_TINTED) != 0u {
        albedo = vec4(albedo.rgb * tint, albedo.a);
    }
    // What is drawn blended near is opaque here, over its bottom: its light, always the open
    // sky's, gives way to what is seen through it. A side is that bottom alone, seen through the
    // fluid of the full chunk before it, and as bright as a bottom, which looks up.
    var light = varyings.light;
    @if(FAR_VIEW)
    if (face.flags & FLAG_SEEN_THROUGH) != 0u {
        let bottom = far_bottom(pack4x8unorm(light), varyings.uv, ddx, ddy);
        let over = select(0.0, albedo.a, in.world_normal.y > 0.5);
        albedo = vec4(mix(bottom, albedo.rgb, over), 1.0);
        pbr_input.N = vec3<f32>(0.0, 1.0, 0.0);
        light = vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    // A hole drawn whole (a cutout block seen from afar, whose faces are among the opaque ones): the
    // mips spread the colour around it over it, and near it would show the shade inside.
    let alpha_mode = pbr_input.material.flags & STANDARD_MATERIAL_FLAGS_ALPHA_MODE_RESERVED_BITS;
    if ((look.z & FRAMES_HOLES) != 0u
        && alpha_mode == STANDARD_MATERIAL_FLAGS_ALPHA_MODE_OPAQUE) {
        albedo = vec4(albedo.rgb * mix(shading_look.hole_light, 1.0, albedo.a), 1.0);
    }
    pbr_input.material.base_color = alpha_discard(
        pbr_input.material.flags,
        pbr_input.material.alpha_cutoff,
        albedo,
    );

    var out: FragmentOutput;
    // The face's brightness, the AO level (`place.w`) with the look's curve, and the voxel
    // light (ADR 0042): the sky's and the blocks' own, the brighter per channel.
    out.color = shade_lit(pbr_input, varyings.place.w, light, shading_look, frame_light);
    // What glows is drawn over it as it is, whatever the shade, the light and the occlusion.
    var glow = glow_at(image, uv, ddx_turned, ddy_turned, tint);
    if (fade > 0.0) {
        glow = mix(glow, glow_at(next, uv, ddx_turned, ddy_turned, tint), fade);
    }
    out.color = vec4<f32>(
        out.color.rgb * (1.0 - glow.a) + glow.rgb,
        max(out.color.a, glow.a),
    );
    // The fog, of the sky's colour (the camera has no tonemapping, ADR 0044).
    out.color = with_fog(pbr_input, out.color, frame_light);
    // Over the fog: a heavy chunk is to be seen from afar.
    @if(TRIANGLE_HEAT)
    out.color = vec4<f32>(
        mix(out.color.rgb, heat_colour(mesh_functions::get_tag(varyings.look.w)), HEAT_SHARE),
        out.color.a,
    );
    return out;
}
