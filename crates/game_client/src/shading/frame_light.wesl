// What every lit pixel of a frame shares (ADR 0080), one storage buffer at binding 111 of each
// lit material: written in place by `game_client::shading::frame_light`, so what changes with the
// hour touches no material and no mesh. A library: imported as
// `game_client::shading::frame_light`, no entry point.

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
}
