// Particles (ADR 0083): squares placed by the vertex stage from the buffer `ParticleMaterial` shares
// between its two instances, lit by the light of the cell each is in and by the held one, whatever way
// they face.
//
// No prepass, no shadow pass. The colour of what is seen through is multiplied by its alpha.

import bevy_pbr::render::{
    mesh_view_bindings as view_bindings,
    view_transformations::position_world_to_clip,
};
import bevy_render::color_operations::srgb_to_linear;
import game_client::shading::frame_light::FrameLight;
import game_client::shading::lighting::{ShadingLook, brightness_at, fog_hides, under_fog};

// `Sprite::words` in `particles.rs` (same order: checked by a test).
struct Particle {
    // Its middle, and its size in blocks.
    place: vec4<f32>,
    // The way it is long, and its turn in radians.
    axis: vec4<f32>,
    // The colour and the opacity in 8 bits each; the light and its own; what it shows and how; the
    // piece of the image.
    packed: vec4<u32>,
}

struct Particles {
    // How many are cut, then how many are seen through.
    counts: vec4<u32>,
    all: array<Particle>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0)
var<storage, read> particles: Particles;
@group(constants::MATERIAL_BIND_GROUP) @binding(1)
var blocks: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2)
var pictures: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(3)
var<uniform> blended: u32;
@group(constants::MATERIAL_BIND_GROUP) @binding(110)
var<uniform> shading_look: ShadingLook;
@group(constants::MATERIAL_BIND_GROUP) @binding(111)
var<storage, read> frame_light: FrameLight;

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) @interpolate(flat) color: vec4<f32>,
    // Red, green, blue, then the sky's.
    @location(3) @interpolate(flat) light: vec4<f32>,
    @location(4) @interpolate(flat) glow: f32,
    @location(5) @interpolate(flat) image: vec2<u32>,
}

const BLOCK: u32 = 1u;
const PICTURE: u32 = 2u;

const UPRIGHT: u32 = 1u;
const FLAT: u32 = 2u;
const ALONG: u32 = 3u;

// `across` when `a` and `b` are the same way.
fn aside(a: vec3<f32>, b: vec3<f32>, across: vec3<f32>) -> vec3<f32> {
    let side = cross(a, b);
    let long = length(side);
    return select(across, side / max(long, 1e-6), long > 1e-4);
}

@vertex
fn vertex(@location(0) corner: vec3<f32>) -> Varyings {
    var out: Varyings;
    let number = u32(corner.z + 0.5);
    let count = select(particles.counts.x, particles.counts.y, blended != 0u);
    if number >= count {
        // Every corner of the square at one place: nothing is drawn.
        out.position = vec4<f32>(0.0, 0.0, 0.0, 1.0);
        return out;
    }
    let one = particles.all[number + select(0u, particles.counts.x, blended != 0u)];
    let camera = view_bindings::view.world_from_view;
    let eye = view_bindings::view.world_position.xyz - one.place.xyz;
    var right = camera[0].xyz;
    var up = camera[1].xyz;
    var turn = one.axis.w;
    let facing = (one.packed.z >> 18u) & 3u;
    if facing == UPRIGHT {
        up = vec3<f32>(0.0, 1.0, 0.0);
        right = aside(up, eye, right);
    } else if facing == FLAT {
        right = vec3<f32>(1.0, 0.0, 0.0);
        up = vec3<f32>(0.0, 0.0, -1.0);
    } else if facing == ALONG {
        right = aside(one.axis.xyz, eye, right);
        up = one.axis.xyz;
        turn = 0.0;
    }
    let along = vec2<f32>(cos(turn), sin(turn));
    let place = vec2<f32>(
        corner.x * along.x - corner.y * along.y,
        corner.x * along.y + corner.y * along.x,
    );
    let world = one.place.xyz + (right * place.x + up * place.y) * one.place.w * 0.5;

    out.position = position_world_to_clip(world);
    out.world_position = world;
    out.uv = vec2<f32>(corner.x, -corner.y) * 0.5 + vec2<f32>(0.5);
    let color = unpack4x8unorm(one.packed.x);
    out.color = vec4<f32>(srgb_to_linear(color.rgb), color.a);
    let light = one.packed.y;
    out.light = vec4<f32>(
        f32(light & 15u),
        f32((light >> 4u) & 15u),
        f32((light >> 8u) & 15u),
        15.0 - f32((light >> 12u) & 15u),
    ) / 15.0;
    out.glow = f32((light >> 16u) & 255u) / 255.0;
    out.image = one.packed.zw;
    return out;
}

@fragment
fn fragment(in: Varyings) -> @location(0) vec4<f32> {
    var color = in.color;
    let shows = (in.image.x >> 16u) & 3u;
    if shows != 0u {
        let first = vec2<u32>(in.image.y & 255u, (in.image.y >> 8u) & 255u);
        let side = (in.image.y >> 16u) & 255u;
        let inside = clamp(in.uv * f32(side), vec2<f32>(0.0), vec2<f32>(f32(side) - 0.5));
        let texel = vec2<i32>(first + vec2<u32>(inside));
        let layer = i32(in.image.x & 0xffffu);
        var shown = vec4<f32>(1.0);
        if shows == BLOCK {
            shown = textureLoad(blocks, texel, layer, 0);
        } else if shows == PICTURE {
            shown = textureLoad(pictures, texel, layer, 0);
        }
        // The alpha says something else than a hole.
        if ((in.image.x >> 21u) & 1u) != 0u {
            shown.a = 1.0;
        }
        color *= shown;
    }
    if color.a < select(0.5, 0.004, blended != 0u) {
        discard;
    }
    let light = brightness_at(in.world_position, in.light, shading_look, frame_light);
    var lit = color.rgb * max(light, vec3<f32>(in.glow));
    let hidden = fog_hides(in.world_position);
    let adds = ((in.image.x >> 20u) & 1u) != 0u;
    if adds {
        // Under the fog there is only less of it to add.
        return vec4<f32>(lit * color.a * (1.0 - hidden), 0.0);
    }
    if hidden > 0.0 {
        lit = under_fog(lit, in.position.xy, hidden, frame_light);
    }
    if blended != 0u {
        return vec4<f32>(lit * color.a, color.a);
    }
    return vec4<f32>(lit, 1.0);
}
