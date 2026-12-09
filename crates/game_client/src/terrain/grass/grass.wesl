// Grass card shader (`game_client::terrain::grass`, steps G0 to G3): sprite cards on grass
// blocks, drawn with `GrassMaterial` (Bevy's StandardMaterial extended with the block texture
// array, `GrassLook`, `GrassShape` and `GrassInteraction`), alpha cutout, both faces.
//
// One file holds the main pass and the prepass entry points, chosen by Bevy's
// `PREPASS_PIPELINE` shader def (the pattern of bevy_pbr 0.20.1 `render/pbr.wesl`), so both
// vertex stages place the cards with the same `card_world_position` (distance fade, view
// lean, wind, characters): the depth prepass sees the cards the main pass draws, where it
// draws them.
//
// Vertex data (`game_client::terrain::grass::cards::Cards::into_mesh`):
// - `position`: card corner, relative to the chunk (the entity's transform places the chunk);
// - `normal`: up (0, 1, 0): cards are lit like the ground they stand on, whatever their yaw;
// - `uv`: sprite coordinates, spanning only the sprite's opaque texels;
// - `uv_b`: (height on the card: 0 at the root, 1 at the tip; layer of the texture array);
// - `color`: rgb = tint of the block under the card (linear), a = 1;
// - `root` (location 10, `ATTRIBUTE_CARD_ROOT`, added to Bevy's vertex layout by
//   `GrassExtension::specialize` in both passes): the card's root, relative to the chunk.

import bevy_pbr::render::{
    mesh_functions,
    mesh_view_bindings,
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
    pbr_functions::{alpha_discard, main_pass_post_lighting_processing},
    pbr_types::PbrInput,
};
// The toon lighting shared with the terrain (step P7); forward pass only (`light_grass`).
@if(!PREPASS_PIPELINE)
import game_client::toon::lighting::{ToonLook, toon_shade};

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

// `game_client::terrain::grass::material::GrassShape` (same fields, same order: checked by a
// test there): what the vertex stage does to the cards. Every value is made safe on the Rust
// side (no zero divisor, no NaN).
struct GrassShape {
    // Cards shrink toward their root over the last `1 / fade_inv_band` blocks before
    // `fade_end` (the build radius), from the camera.
    fade_end: f32,
    fade_inv_band: f32,
    // Lean away from the camera per block of height, seen from straight above.
    view_lean: f32,
    // Largest horizontal displacement per block of height (wind plus lean).
    max_bend: f32,
    // Unit direction the wind blows toward (world x, z), zero for none.
    wind_direction: vec2<f32>,
    // Gust: displacement per block of height at the strongest, noise cells per block, scroll
    // along the wind in cells (`game_client::terrain::grass::wind::WindPhases`).
    gust_strength: f32,
    gust_inv_scale: f32,
    gust_scroll: f32,
    // Flutter: the same for the fast, small, signed noise.
    flutter_strength: f32,
    flutter_inv_scale: f32,
    flutter_scroll: f32,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(103)
var<uniform> grass_shape: GrassShape;

// `game_client::terrain::grass::interaction::INTERACTOR_CAPACITY` (checked by a test): the
// length of the interactor array.
const INTERACTOR_CAPACITY: u32 = 16;

// `game_client::terrain::grass::material::GrassInteraction` (same fields, same order: checked
// by a test there): the characters the cards bend away from. Made safe on the Rust side
// (`count` at most the capacity, a radius above zero for every interactor in use).
struct GrassInteraction {
    // Interactors in use.
    count: u32,
    // Displacement per block of height of a card rooted at an interactor's feet.
    strength: f32,
    // World feet position (xyz) and reach radius in blocks (w) of each interactor, the local
    // player first.
    interactors: array<vec4<f32>, INTERACTOR_CAPACITY>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(104)
var<uniform> grass_interaction: GrassInteraction;

// `game_client::toon::lighting::ToonLook`, at `TOON_LOOK_BINDING` (checked by a test there),
// the terrain's values: the ground's light bands run through the grass.
@if(!PREPASS_PIPELINE)
@group(constants::MATERIAL_BIND_GROUP) @binding(110)
var<uniform> toon_look: ToonLook;

// `game_client::terrain::grass::wind::WIND_PERIOD_CELLS` (checked by a test): the wind noises
// repeat every this many cells along the wind, the period of the wrapped scroll phases, so
// the wind never jumps when a phase wraps. A power of two: the lattice index is masked.
const WIND_PERIOD_CELLS: i32 = 256;
// Lattice offsets across the wind, so the two wind noises (and the colour noise) never share
// cells.
const GUST_SALT: i32 = 7919;
const FLUTTER_SALT: i32 = 104729;

// World position of a card corner `position` of the card rooted at `root` (both relative to
// the chunk), shrunk with distance, leant away from a camera looking down, bent by the wind
// and pushed aside by nearby characters. Shared by the main pass and the prepass, so their
// depths always agree. Each card turns as one piece about its root, which never moves: the
// per-card values (fade, lean, wind, push) are computed at the root, the same for its four
// corners. A bent card does not stretch (its spine keeps its length), so a point never
// rises, and it moves across by at most `max_bend` per block of height: the entity's `Aabb`
// (`Cards::aabb`) holds it.
fn card_world_position(
    world_from_local: mat4x4<f32>,
    position: vec3<f32>,
    root: vec3<f32>,
) -> vec4<f32> {
    let world_root =
        mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(root, 1.0)).xyz;
    let world_corner =
        mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(position, 1.0)).xyz;
    // The corner from the root, shrunk to nothing at the build radius.
    let offset = (world_corner - world_root) * fade(world_root);
    let height = offset.y;
    // Where characters press the grass, the push replaces the wind (a pressed card does not
    // sway); the lean, a view correction, stays.
    let push = interaction_push(world_root);
    var bend = wind_bend(world_root.xz) * (1.0 - push.z) + push.xy + view_lean(world_root);
    let amount = length(bend);
    if amount > grass_shape.max_bend {
        bend *= grass_shape.max_bend / amount;
    }
    // Height `h` becomes `bend × h` across and `sqrt(1 - |bend|²) × h` up: the card's spine
    // keeps its length (`max_bend` < 1).
    let up = height * sqrt(1.0 - dot(bend, bend));
    let moved = vec3<f32>(offset.x + bend.x * height, up, offset.z + bend.y * height);
    return vec4<f32>(world_root + moved, 1.0);
}

// Size factor of a card rooted at `world_root`: 1 up to the fade band, then smoothly down to
// 0 at `fade_end`. Distance from the camera that decides visibility ranges (the main camera,
// also for any other view), so every pass agrees.
fn fade(world_root: vec3<f32>) -> f32 {
    let distance = length(world_root - mesh_view_bindings::view.lod_view_world_position);
    let f = clamp((grass_shape.fade_end - distance) * grass_shape.fade_inv_band, 0.0, 1.0);
    return f * f * (3.0 - 2.0 * f);
}

// Perspective correction: seen from above, upright cards show their edges and the ground
// shows through, so card tips lean away from the camera, more as the view looks down (sine of
// the angle below the horizon). Displacement per block of height, world (x, z).
fn view_lean(world_root: vec3<f32>) -> vec2<f32> {
    let to_card = world_root - mesh_view_bindings::view.lod_view_world_position;
    let distance = length(to_card);
    let across = length(to_card.xz);
    if distance < 1e-4 || across < 1e-4 {
        return vec2<f32>(0.0);
    }
    let down = clamp(-to_card.y / distance, 0.0, 1.0);
    return to_card.xz / across * (grass_shape.view_lean * down);
}

// Characters pushing a card rooted at `world_root` aside: xy = displacement per block of
// height (world x, z), away from each interactor within its radius, summed; z = how much they
// press it, in [0, 1]. Weight 1 at the feet, down to 0 at the radius with a smoothstep. The
// distance counts across from the feet; vertically, a root from the feet up to one radius
// above them counts as level (cards on a step at the shins bend), higher roots and roots
// below the feet are that much farther (cards under a character jumping or flying over them
// bend less, then not at all). A card right under the feet has no direction to go: it is
// only pressed (wind stilled), hidden by the legs.
fn interaction_push(world_root: vec3<f32>) -> vec3<f32> {
    var push = vec2<f32>(0.0);
    var press = 0.0;
    let count = min(grass_interaction.count, INTERACTOR_CAPACITY);
    for (var i = 0u; i < count; i += 1u) {
        let interactor = grass_interaction.interactors[i];
        let radius = interactor.w;
        let to_card = world_root - interactor.xyz;
        let across = length(to_card.xz);
        let off_level = max(-to_card.y, 0.0) + max(to_card.y - radius, 0.0);
        let t = clamp(1.0 - length(vec2<f32>(across, off_level)) / radius, 0.0, 1.0);
        let weight = t * t * (3.0 - 2.0 * t);
        if across > 1e-4 {
            push += to_card.xz / across * weight;
        }
        press += weight;
    }
    return vec3<f32>(push * grass_interaction.strength, min(press, 1.0));
}

// The wind at a card's root (world x, z): displacement per block of height, along the wind.
// Two value noises in a frame turned with the wind, sampled once per card and scrolled along
// the wind by their phases: a slow, large gust in [0, 1) (tips always pushed downwind, more
// in gusts) and a fast, small flutter in [-1, 1) (tips swinging), stronger in gusts. A pure
// function of the position and the phases: no RNG, the same on every client.
fn wind_bend(world_root: vec2<f32>) -> vec2<f32> {
    let direction = grass_shape.wind_direction;
    let frame = vec2<f32>(
        dot(world_root, direction),
        dot(world_root, vec2<f32>(-direction.y, direction.x)),
    );
    let gust = wind_noise(
        frame * grass_shape.gust_inv_scale - vec2<f32>(grass_shape.gust_scroll, 0.0),
        GUST_SALT,
    );
    let flutter = wind_noise(
        frame * grass_shape.flutter_inv_scale - vec2<f32>(grass_shape.flutter_scroll, 0.0),
        FLUTTER_SALT,
    ) * 2.0 - 1.0;
    let amount = grass_shape.gust_strength * gust
        + grass_shape.flutter_strength * flutter * mix(0.5, 1.0, gust);
    return direction * amount;
}

// Smooth value noise in [0, 1) whose lattice repeats every `WIND_PERIOD_CELLS` cells along x
// (the wind), offset by `salt` cells along y.
fn wind_noise(p: vec2<f32>, salt: i32) -> f32 {
    let cell = floor(p);
    let f = p - cell;
    let s = f * f * (3.0 - 2.0 * f);
    let c = vec2<i32>(cell);
    // `&` on the two's complement bits: the wrapped index of negative cells too.
    let x0 = c.x & (WIND_PERIOD_CELLS - 1);
    let x1 = (c.x + 1) & (WIND_PERIOD_CELLS - 1);
    let y0 = c.y + salt;
    let a = cell_value(vec2<i32>(x0, y0));
    let b = cell_value(vec2<i32>(x1, y0));
    let d = cell_value(vec2<i32>(x0, y0 + 1));
    let e = cell_value(vec2<i32>(x1, y0 + 1));
    return mix(mix(a, b, s.x), mix(d, e, s.x), s.y);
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
fn vertex(
    vertex_in: forward_io::Vertex,
    @location(10) root: vec3<f32>,
) -> forward_io::VertexOutput {
    let vertex = forward_io::decompress_vertex(vertex_in, vertex_in.instance_index);
    let world_from_local = mesh_functions::get_world_from_local(vertex_in.instance_index);
    var out: forward_io::VertexOutput;
    out.world_position = card_world_position(world_from_local, vertex.position, root);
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

// Lighting hook (step P7, `game_client::toon::lighting`): the toon lighting shared with
// `terrain.wesl`, with the vertex normal, the ground's up normal, so grass is lit like the top
// face it stands on and the ground's light bands run through it unchanged. No AO on grass
// (level 1). Keep every lighting call of this shader here.
@if(!PREPASS_PIPELINE)
fn light_grass(pbr_input: PbrInput) -> vec4<f32> {
    return toon_shade(pbr_input, 1.0, toon_look);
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
    out.color = light_grass(pbr_input);
    // Fog, and tonemapping when the camera is not HDR.
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}

// Prepass (depth, and normals or motion vectors when a camera asks for them): the same card
// positions, the same cutout.

@if(PREPASS_PIPELINE)
@vertex
fn vertex(
    vertex_in: prepass_io::Vertex,
    @location(10) root: vec3<f32>,
) -> prepass_io::VertexOutput {
    let vertex = prepass_io::decompress_vertex(vertex_in, vertex_in.instance_index);
    let world_from_local = mesh_functions::get_world_from_local(vertex_in.instance_index);
    var out: prepass_io::VertexOutput;
    out.world_position = card_world_position(world_from_local, vertex.position, root);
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
// The previous frame's transform, but this frame's wind and characters: the motion vectors
// miss the sway and the push (nothing uses them yet; keep last frame's `GrassShape` and
// `GrassInteraction` if TAA or motion blur ever does).
@if(MOTION_VECTOR_PREPASS)
    out.previous_world_position = card_world_position(
        mesh_functions::get_previous_world_from_local(vertex_in.instance_index),
        vertex.position,
        root,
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
// Alpha 0 marks "no outline here" for the toon outline post-process
// (`game_client::toon::outline`): thin cards would get a dark rim each.
@if(NORMAL_PREPASS)
    out.normal = vec4<f32>(in.world_normal * 0.5 + vec3<f32>(0.5), 0.0);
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
