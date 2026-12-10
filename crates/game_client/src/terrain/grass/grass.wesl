// Grass shader (`game_client::terrain::grass`, steps G0 to G3 and G5): geometric blades or
// sprite cards on grass blocks, drawn with `GrassMaterial` (Bevy's StandardMaterial extended
// with the block texture array, `GrassLook`, `GrassShape` and `GrassInteraction`), both faces.
//
// One file holds the main pass and the prepass entry points, chosen by Bevy's
// `PREPASS_PIPELINE` shader def (the pattern of bevy_pbr 0.20.1 `render/pbr.wesl`), so both
// vertex stages place the grass with the same `grass_world_position` (distance fade, view
// lean, wind, characters): the depth prepass sees the grass the main pass draws, where it
// draws it. The `GRASS_BLADES` def (added by `GrassExtension::specialize` for meshes with the
// blade attribute) picks the blade path; without it, the card path.
//
// Card vertices (`game_client::terrain::grass::cards::Cards::into_mesh`):
// - `position`: card corner, relative to the chunk (the entity's transform places the chunk);
// - `normal`: up (0, 1, 0): cards are lit like the ground they stand on, whatever their yaw;
// - `uv`: sprite coordinates, spanning only the sprite's opaque texels;
// - `uv_b`: (height on the card: 0 at the root, 1 at the tip; layer of the texture array);
// - `color`: rgb = tint of the block under the card (linear), a = 1;
// - `extra` (location 10, `ATTRIBUTE_CARD_ROOT`, a `Float32x3`, so w = 1): the card's root.
// Blade vertices (`game_client::terrain::grass::blades::Blades::into_mesh`, `GRASS_BLADES`):
// - `position`: the blade's root, relative to the chunk;
// - `uv`: (how far up the blade: 0 at the root, 1 at the tip; signed half width of the blade
//   at that height, in blocks: negative on the left vertex, positive on the right, 0 at the
//   tip);
// - `uv_b`: (rank of the blade in its block; a value in [0, 1) of the blade);
// - `color`: rgb = tint of the block under the blade times its kind's tint (linear), a = its
//   bend room, packed (`bend_room`);
// - `extra` (location 10, `ATTRIBUTE_BLADE`): the vertex's still offset from the root (xyz,
//   lean, curve and width included) and the blade's yaw at that height (w, twist included).
//   No normal: the vertex faces `blade_facing(yaw)`, the side its triangles wind
//   counter-clockwise from.
// `extra` is the attribute `GrassExtension::specialize` adds to both passes' vertex layouts.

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
    // Brightness factor at the root and at the tip (of the sprite for cards, of the block's
    // tint for blades).
    root_value: f32,
    tip_value: f32,
    // Warm shift of the tip (more red, less blue).
    tip_warmth: f32,
    // Relative strength and cell size (blocks) of the colour noise.
    noise_strength: f32,
    noise_scale: f32,
    // Blades: brightness and hue jitter from blade to blade, extra brightness of their upper
    // part against the sun, share of the blade's own normal in its lighting normal (0..=1).
    value_jitter: f32,
    hue_jitter: f32,
    translucency: f32,
    normal_blend: f32,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(102)
var<uniform> grass_look: GrassLook;

// `game_client::terrain::grass::material::GrassShape` (same fields, same order: checked by a
// test there): what the vertex stage does to the grass. Every value is made safe on the Rust
// side (no zero divisor, no NaN).
struct GrassShape {
    // Grass shrinks toward its root over the last `1 / fade_inv_band` blocks before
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
    // Rolling waves: displacement per block of height on a crest, wavelengths per block,
    // scroll in wavelengths, share of a wave that bends (> 0), shift of the fronts by the gust
    // noise in wavelengths.
    wave_strength: f32,
    wave_inv_length: f32,
    wave_scroll: f32,
    wave_band: f32,
    wave_meander: f32,
    // Blade density (`game_client::terrain::grass::blades::Density`): blades per block at
    // full density, every blade shown up to `density_full_radius`, then `density_slope` less
    // per block down to `min_density` (> 0); survivors widen up to `max_widen`.
    blades: f32,
    density_full_radius: f32,
    density_slope: f32,
    min_density: f32,
    max_widen: f32,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(103)
var<uniform> grass_shape: GrassShape;

// `game_client::terrain::grass::interaction::INTERACTOR_CAPACITY` (checked by a test): the
// length of the interactor array.
const INTERACTOR_CAPACITY: u32 = 16;

// `game_client::terrain::grass::material::GrassInteraction` (same fields, same order: checked
// by a test there): the characters the grass bends away from. Made safe on the Rust side
// (`count` at most the capacity, a radius above zero for every interactor in use).
struct GrassInteraction {
    // Interactors in use.
    count: u32,
    // Displacement per block of height of grass rooted at an interactor's feet.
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
// A second lattice row for the hue jitter of a blade, apart from its value jitter.
const HUE_SALT: i32 = 977;
const TAU: f32 = 6.283185307179586;
const UP: vec3<f32> = vec3<f32>(0.0, 1.0, 0.0);

// A grass vertex before `grass_world_position` moves it, relative to the chunk.
struct GrassPoint {
    // Where the vertex stands still (a blade's thinned and widened by distance).
    position: vec3<f32>,
    // The root of its card or blade: the pivot of every bend, where the wind is sampled.
    root: vec3<f32>,
    // How far up its card or blade: 0 at the root, 1 at the tip.
    t: f32,
    // Offset of the flutter noise, in cells: a blade's own, 0 for a card.
    phase: f32,
    // Largest bend toward -x, +x, -z and +z, as shares of `max_bend`: a blade near a closed
    // edge of its block bends less over it (`bend_room`); 1 for a card.
    bend_room: vec4<f32>,
}

// The vertex `position`, `uv`, `uv_b`, `extra` and the alpha of its colour (`packed_room`,
// see the top of the file) as a `GrassPoint`. A blade is thinned out by rank with distance and
// its survivors widened (`blade_offset`); a card is taken as it is.
fn grass_point(
    world_from_local: mat4x4<f32>,
    position: vec3<f32>,
    uv: vec2<f32>,
    uv_b: vec2<f32>,
    extra: vec4<f32>,
    packed_room: f32,
) -> GrassPoint {
    var point: GrassPoint;
@if(GRASS_BLADES) {
    let world_root =
        mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(position, 1.0)).xyz;
    point.root = position;
    point.position = position + blade_offset(world_root, extra.xyz, extra.w, uv_b.x, uv.y);
    point.t = uv.x;
    point.phase = uv_b.y;
    point.bend_room = bend_room(packed_room);
}
@if(!GRASS_BLADES) {
    point.root = extra.xyz;
    point.position = position;
    point.t = uv_b.x;
    point.phase = 0.0;
    point.bend_room = vec4<f32>(1.0);
}
    return point;
}

// A blade's bend room (`game_client::terrain::grass::blades::BendRoom`): the alpha byte of
// its colour holds four 2-bit values, toward -x, +x, -z and +z from the low bits up, each in
// thirds of `max_bend`. Read back as shares of `max_bend`.
fn bend_room(packed: f32) -> vec4<f32> {
    let bits = u32(round(clamp(packed, 0.0, 1.0) * 255.0));
    let room = vec4<u32>(bits, bits >> 2u, bits >> 4u, bits >> 6u) & vec4<u32>(3u);
    return vec4<f32>(room) / 3.0;
}

// World position of grass vertex `point`, shrunk with distance, leant away from a camera
// looking down, bent by the wind and pushed aside by nearby characters. Shared by the main
// pass and the prepass, so their depths always agree. The root never moves, and the bend
// (fade, lean, wind, push) is computed at the root, the same for every vertex of a card or
// blade, then held within the blade's bend room on each side (no hanging over a step). A vertex `h` above the root, a fraction `t` of the way up, moves across by
// `bend × t × h`: a card (`t` 1 at its top edge, its bottom edge at `h` 0) turns as one piece;
// a blade (`h` about `t` times its height) curves, its tip bending most. It sinks so as to
// keep its distance to the root along the stalk, so a vertex never rises and moves across by
// at most `max_bend` per block of height: the entity's `Aabb` (`Cards::aabb`, `Blades::aabb`)
// holds it.
fn grass_world_position(world_from_local: mat4x4<f32>, point: GrassPoint) -> vec4<f32> {
    let world_root =
        mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(point.root, 1.0)).xyz;
    let world_point =
        mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(point.position, 1.0)).xyz;
    // The vertex from the root, shrunk to nothing at the build radius.
    let offset = (world_point - world_root) * fade(world_root);
    let height = offset.y;
    // Where characters press the grass, the push replaces the wind (pressed grass does not
    // sway); the lean, a view correction, stays.
    let push = interaction_push(world_root);
    var bend = wind_bend(world_root.xz, point.phase) * (1.0 - push.z) + push.xy
        + view_lean(world_root);
    let amount = length(bend);
    if amount > grass_shape.max_bend {
        bend *= grass_shape.max_bend / amount;
    }
    // Toward each closed side of its block, a blade bends only as far as keeps it over the
    // block (and the edge slack): x and z in the chunk's axes, which the world's share (the
    // chunk entity is only translated).
    let room = point.bend_room * grass_shape.max_bend;
    bend = clamp(bend, -room.xz, room.yw);
    // `max_bend` < 1 and `t` ≤ 1: the root stays put and the square root stays real.
    let lean = bend * clamp(point.t, 0.0, 1.0);
    let up = height * sqrt(1.0 - dot(lean, lean));
    let moved = vec3<f32>(offset.x + lean.x * height, up, offset.z + lean.y * height);
    return vec4<f32>(world_root + moved, 1.0);
}

// Size factor of grass rooted at `world_root`: 1 up to the fade band, then smoothly down to
// 0 at `fade_end`. Distance from the camera that decides visibility ranges (the main camera,
// also for any other view), so every pass agrees.
fn fade(world_root: vec3<f32>) -> f32 {
    let distance = length(world_root - mesh_view_bindings::view.lod_view_world_position);
    let f = clamp((grass_shape.fade_end - distance) * grass_shape.fade_inv_band, 0.0, 1.0);
    return f * f * (3.0 - 2.0 * f);
}

// Share of the blades shown at `distance` blocks from the camera:
// `game_client::terrain::grass::blades::Density::at`, which picks the blades each mesh holds.
fn blade_density(distance: f32) -> f32 {
    return clamp(
        1.0 - (distance - grass_shape.density_full_radius) * grass_shape.density_slope,
        grass_shape.min_density,
        1.0,
    );
}

// The side a blade of yaw `yaw` faces (across × up): its front faces.
fn blade_facing(yaw: f32) -> vec3<f32> {
    return vec3<f32>(-sin(yaw), 0.0, cos(yaw));
}

// The still offset `offset` of a vertex of the blade of rank `rank` rooted at `world_root`,
// `yaw` and `half_width` (signed) its yaw and half width at that height, thinned and widened
// with distance: the blades of rank past the density's share of `blades` shrink to their
// root (the last one partly, so nothing pops), and the survivors widen by `1 / sqrt(density)`
// up to `max_widen`, across the blade only (the spine, leant or curved, stays).
fn blade_offset(
    world_root: vec3<f32>,
    offset: vec3<f32>,
    yaw: f32,
    rank: f32,
    half_width: f32,
) -> vec3<f32> {
    let distance = length(world_root - mesh_view_bindings::view.lod_view_world_position);
    let density = blade_density(distance);
    let shown = clamp(grass_shape.blades * density - rank, 0.0, 1.0);
    let across = vec3<f32>(cos(yaw), 0.0, sin(yaw));
    let widen = min(inverseSqrt(density), grass_shape.max_widen);
    let widened = offset + across * (half_width * (widen - 1.0));
    return widened * shown;
}

// Perspective correction: seen from above, upright grass shows its edges and the ground
// shows through, so tips lean away from the camera, more as the view looks down (sine of the
// angle below the horizon). Displacement per block of height, world (x, z).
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

// Characters pushing grass rooted at `world_root` aside: xy = displacement per block of
// height (world x, z), away from each interactor within its radius, summed; z = how much they
// press it, in [0, 1]. Weight 1 at the feet, down to 0 at the radius with a smoothstep. The
// distance counts across from the feet; vertically, a root from the feet up to one radius
// above them counts as level (grass on a step at the shins bends), higher roots and roots
// below the feet are that much farther (grass under a character jumping or flying over it
// bends less, then not at all). Grass right under the feet has no direction to go: it is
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

// The wind at a root (world x, z), `phase` cells into the flutter noise: displacement per
// block of height, along the wind. Sampled once per card or blade, in a frame turned with
// the wind:
// - a slow, large gust noise in [0, 1) scrolled along the wind (tips always pushed
//   downwind, more in gusts);
// - rolling waves: a sine across the wind travelling downwind, sharpened into crests
//   (`wave_band` of each wave) so bands of bent grass sweep the field between calm ones,
//   their fronts shifted by the gust noise so they meander;
// - a fast, small flutter in [-1, 1) (tips swinging), stronger in gusts and on crests, each
//   blade at its own phase.
// A pure function of the position and the phases: no RNG, the same on every client.
fn wind_bend(world_root: vec2<f32>, phase: f32) -> vec2<f32> {
    let direction = grass_shape.wind_direction;
    let frame = vec2<f32>(
        dot(world_root, direction),
        dot(world_root, vec2<f32>(-direction.y, direction.x)),
    );
    let gust = wind_noise(
        frame * grass_shape.gust_inv_scale - vec2<f32>(grass_shape.gust_scroll, 0.0),
        GUST_SALT,
    );
    // `fract` first: the sine's argument stays small however far from the origin.
    let wave = fract(
        frame.x * grass_shape.wave_inv_length - grass_shape.wave_scroll
            + grass_shape.wave_meander * gust,
    );
    let swell = 0.5 + 0.5 * sin(TAU * wave);
    let crest = smoothstep(1.0 - grass_shape.wave_band, 1.0, swell);
    let flutter = wind_noise(
        frame * grass_shape.flutter_inv_scale
            - vec2<f32>(grass_shape.flutter_scroll - phase, 0.0),
        FLUTTER_SALT,
    ) * 2.0 - 1.0;
    let amount = grass_shape.gust_strength * gust + grass_shape.wave_strength * crest
        + grass_shape.flutter_strength * flutter * mix(0.5, 1.0, max(gust, crest));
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

// Colour factors shared by both styles at height `t` (0 root, 1 tip) of grass at
// `world_xz`: the root-to-tip value ramp, warmer toward the tip, and clumps of lighter and
// darker grass a few blocks wide.
fn grass_shade(t: f32, world_xz: vec2<f32>) -> vec3<f32> {
    let value = mix(grass_look.root_value, grass_look.tip_value, t);
    let warmth = grass_look.tip_warmth;
    let warm = mix(vec3<f32>(1.0), vec3<f32>(1.0 + warmth, 1.0 + 0.5 * warmth, 1.0 - warmth), t);
    let noise = value_noise(world_xz / grass_look.noise_scale) * 2.0 - 1.0;
    return warm * (value * (1.0 + grass_look.noise_strength * noise));
}

@if(!PREPASS_PIPELINE)
@vertex
fn vertex(
    vertex_in: forward_io::Vertex,
    @location(10) extra: vec4<f32>,
) -> forward_io::VertexOutput {
    let vertex = forward_io::decompress_vertex(vertex_in, vertex_in.instance_index);
    let world_from_local = mesh_functions::get_world_from_local(vertex_in.instance_index);
    // Vertex colours are in both styles' meshes; without them, no bend limit.
    var packed_room = 1.0;
@if(VERTEX_COLORS)
    packed_room = vertex.color.a;
    let point = grass_point(
        world_from_local, vertex.position, vertex.uv, vertex.uv_b, extra, packed_room);
    var out: forward_io::VertexOutput;
    out.world_position = grass_world_position(world_from_local, point);
    out.position = position_world_to_clip(out.world_position.xyz);
@if(VERTEX_NORMALS)
    out.world_normal = mesh_functions::mesh_normal_local_to_world(vertex.normal, vertex_in.instance_index);
@if(GRASS_BLADES)
    out.world_normal = mesh_functions::mesh_normal_local_to_world(blade_facing(extra.w), vertex_in.instance_index);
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

// A card's colour: the sprite texel times the tint and the shared ramp.
@if(!PREPASS_PIPELINE)
fn card_albedo(in: forward_io::VertexOutput) -> vec4<f32> {
    let texel = sprite_texel(in.uv, in.uv_b);
    let tip = clamp(in.uv_b.x, 0.0, 1.0);
    return vec4<f32>(texel.rgb * in.color.rgb * grass_shade(tip, in.world_position.xz), texel.a);
}

// A blade's colour, no texture: the block's tint times the shared ramp (darker root, lighter
// and warmer tip), a brightness and hue of its own, and its upper part brighter when the
// camera looks toward the sun (`view_dir`: from the fragment toward the camera), a stand-in
// for light through the blade.
@if(!PREPASS_PIPELINE)
fn blade_albedo(in: forward_io::VertexOutput, view_dir: vec3<f32>) -> vec4<f32> {
    let t = clamp(in.uv.x, 0.0, 1.0);
    let random = in.uv_b.y;
    let brightness = 1.0 + grass_look.value_jitter * (random * 2.0 - 1.0);
    // A second value from the first: a hash of its bits, apart from the colour noise cells.
    let hue_random = cell_value(vec2<i32>(i32(random * 65536.0), HUE_SALT));
    let hue = grass_look.hue_jitter * (hue_random * 2.0 - 1.0);
    // Toward yellow (more red, less blue) or toward blue-green.
    let hue_shift = vec3<f32>(1.0 + hue, 1.0, 1.0 - hue);
    let glow = 1.0 + grass_look.translucency * t * backlight(view_dir);
    let shade = grass_shade(t, in.world_position.xz) * hue_shift * (brightness * glow);
    return vec4<f32>(in.color.rgb * shade, 1.0);
}

// How much the camera looks toward the sun (the first directional light): 0 looking away or
// across, 1 straight into it, squared so it gathers around the sun.
@if(!PREPASS_PIPELINE)
fn backlight(view_dir: vec3<f32>) -> f32 {
    if mesh_view_bindings::lights.n_directional_lights == 0u {
        return 0.0;
    }
    let to_sun = mesh_view_bindings::lights.directional_lights[0].direction_to_light;
    let toward = max(dot(-view_dir, to_sun), 0.0);
    return toward * toward;
}

// A blade's lighting normal: its own facing (`face`, turned toward the camera on back faces)
// blended with the ground's up normal, so blades shade like soft grass and keep the band of
// the ground they grow from. `normal_blend` is in 0..=1 and the two are perpendicular: the
// blend is never zero.
@if(!PREPASS_PIPELINE)
fn blade_normal(face: vec3<f32>, is_front: bool) -> vec3<f32> {
    var blade = UP;
    let length_squared = dot(face, face);
    if length_squared > 1e-8 {
        blade = face * inverseSqrt(length_squared);
        if !is_front {
            blade = -blade;
        }
    }
    return normalize(mix(UP, blade, grass_look.normal_blend));
}

// Lighting hook (step P7, `game_client::toon::lighting`), shared by both styles: the toon
// lighting shared with `terrain.wesl`, with the normal the fragment set (cards: the ground's
// up normal, so grass is lit like the top face it stands on and the ground's light bands run
// through it unchanged; blades: up blended with their own facing, `blade_normal`). No AO on
// grass (level 1). Keep every lighting call of this shader here.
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
    var albedo = vec4<f32>(1.0);
@if(GRASS_BLADES) {
    albedo = blade_albedo(in, pbr_input.V);
    let normal = blade_normal(in.world_normal, is_front);
    pbr_input.world_normal = normal;
    pbr_input.N = normal;
}
@if(!GRASS_BLADES)
    albedo = card_albedo(in);
    // Cutout: below the material's alpha cutoff the fragment is discarded (cards only:
    // blades are opaque).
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

// Prepass (depth, and normals or motion vectors when a camera asks for them): the same
// positions, the same cutout.

@if(PREPASS_PIPELINE)
@vertex
fn vertex(
    vertex_in: prepass_io::Vertex,
    @location(10) extra: vec4<f32>,
) -> prepass_io::VertexOutput {
    let vertex = prepass_io::decompress_vertex(vertex_in, vertex_in.instance_index);
    let world_from_local = mesh_functions::get_world_from_local(vertex_in.instance_index);
    var packed_room = 1.0;
@if(VERTEX_COLORS)
    packed_room = vertex.color.a;
    let point = grass_point(
        world_from_local, vertex.position, vertex.uv, vertex.uv_b, extra, packed_room);
    var out: prepass_io::VertexOutput;
    out.world_position = grass_world_position(world_from_local, point);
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
// Blades write the ground's up normal, as cards do: dense blades would otherwise fill the
// normal buffer with edges.
@if(NORMAL_PREPASS_OR_DEFERRED_PREPASS && GRASS_BLADES)
    out.world_normal = UP;
@if(VERTEX_COLORS)
    out.color = vertex.color;
// The previous frame's transform, but this frame's wind and characters: the motion vectors
// miss the sway and the push (nothing uses them yet; keep last frame's `GrassShape` and
// `GrassInteraction` if TAA or motion blur ever does).
@if(MOTION_VECTOR_PREPASS)
    out.previous_world_position = grass_world_position(
        mesh_functions::get_previous_world_from_local(vertex_in.instance_index),
        point,
    );
@if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = vertex_in.instance_index;
@if(VISIBILITY_RANGE_DITHER)
    out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(
        vertex_in.instance_index, world_from_local[3]);
    return out;
}

// Discards the fragments the main pass discards (same sprite, same cutoff). Cards only.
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
@if(!GRASS_BLADES)
    prepass_cutout(in);
    var out: prepass_io::FragmentOutput;
// Alpha 0 marks "no outline here" for the toon outline post-process
// (`game_client::toon::outline`): thin cards and blades would get a dark rim each (both
// styles: this line has no `GRASS_BLADES` condition).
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

// Depth only: the fragment stage just discards (cards; blades keep every fragment).
@if(PREPASS_PIPELINE && !PREPASS_FRAGMENT)
@fragment
fn fragment(in: prepass_io::VertexOutput) {
@if(!GRASS_BLADES)
    prepass_cutout(in);
}
