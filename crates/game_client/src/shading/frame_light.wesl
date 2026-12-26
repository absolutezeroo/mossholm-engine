// What every lit pixel of a frame shares (ADR 0080), one storage buffer at binding 111 of each
// lit material, and of the sky's own triangle: written in place by
// `game_client::shading::frame_light`, so what changes with the hour touches no material and no
// mesh. With it, the colour of the sky, which the sky and the fog both ask here: what the fog
// hides wholly takes the colour of the sky behind it. A library: imported as
// `game_client::shading::frame_light`, no entry point.

import bevy_render::color_operations::{linear_to_srgb, oklab_to_linear_rgb, srgb_to_linear};

// ADR 0042: the local held light (`game_client::shading::held_light::HeldLight`). `color.rgb`:
// the held block's levels over 15 (0: nothing held lights); `origin.xyz`: where it shines from
// (world blocks).
struct HeldLight {
    color: vec4<f32>,
    origin: vec4<f32>,
}

// `game_client::shading::frame_light::FrameLight::data` (same order: checked by a test).
struct FrameLight {
    held: HeldLight,
    // The light an open sky gives, as a factor of the albedo in linear light: its level times
    // its tint. 1 in each channel is full day.
    sky_light: vec4<f32>,
    // The sky's colours, in Oklab, where a mix keeps its lightness: high up, at the horizon, and
    // at the horizon on the lit side.
    zenith: vec4<f32>,
    horizon: vec4<f32>,
    lit: vec4<f32>,
    // x and y: the lit side, a horizontal unit vector's x and z. z: one over the height, in
    // radians, where the zenith's colour is reached.
    side: vec4<f32>,
}

// The whole buffer, for what draws characters: after what every material reads, the colours laid over
// characters (`game_client::shading::tints::Tints`, ADR 0086), linear, and how much of each. The first
// is none.
struct TintedFrame {
    light: FrameLight,
    tints: array<vec4<f32>, 32>,
}

// `color` with `tint` laid over it, whatever its alpha.
fn with_tint(color: vec4<f32>, tint: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(mix(color.rgb, tint.rgb, tint.a), color.a);
}

// The direction, in the world, of the pixel at `position` (`@builtin(position)`). From the pixel
// and not from what is drawn there, so that the sky and what stands before it get the same. The
// near plane, since the far one is infinitely far; no translation, which would cost precision
// far from the origin.
fn pixel_direction(
    position: vec2<f32>,
    viewport: vec4<f32>,
    view_from_clip: mat4x4<f32>,
    world_from_view: mat4x4<f32>,
) -> vec3<f32> {
    let uv = (position - viewport.xy) / viewport.zw;
    let clip = vec4<f32>(uv * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 1.0, 1.0);
    let near = view_from_clip * clip;
    return normalize((world_from_view * vec4<f32>(near.xyz / near.w, 0.0)).xyz);
}

// The sky's colour in `direction` (a unit vector), linear: the horizon's, warmer or colder on the
// lit side, to the zenith's, most of the way in the first degrees. Below the horizon, the
// horizon's.
fn sky_colour(direction: vec3<f32>, frame: FrameLight) -> vec3<f32> {
    let towards = smoothstep(-0.2, 1.0, dot(direction.xz, frame.side.xy));
    let height = clamp(asin(clamp(direction.y, -1.0, 1.0)) * frame.side.z, 0.0, 1.0);
    let up = 1.0 - (1.0 - height) * (1.0 - height);
    let low = mix(frame.horizon.xyz, frame.lit.xyz, towards);
    return oklab_to_linear_rgb(mix(low, frame.zenith.xyz, up));
}

// `color` (linear) with half a level of noise, times `amount`: the picture has 8 bits a channel,
// and a slow gradient would show its steps. In the shader and not after: once written, the colour
// is rounded. The noise is the one of Bevy's `screen_space_dither`, by Valve.
fn dithered(color: vec3<f32>, position: vec2<f32>, amount: f32) -> vec3<f32> {
    let seed = vec3<f32>(dot(vec2<f32>(171.0, 231.0), position));
    let noise = fract(seed / vec3<f32>(103.0, 71.0, 97.0)) - vec3<f32>(0.5);
    return srgb_to_linear(linear_to_srgb(color) + noise * amount / 255.0);
}
