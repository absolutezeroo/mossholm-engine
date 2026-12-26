// The sky (ADR 0080): one triangle over the whole view, at the far end of the depth range, so it
// shows where nothing opaque is drawn (`game_client::shading::sky::triangle`). Its colour is
// `sky_colour`, the function the fog calls too.

import bevy_render::view::View;
import game_client::shading::frame_light::{FrameLight, dithered, pixel_direction, sky_colour};

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var<storage, read> frame_light: FrameLight;

// Three corners, (-1, -1), (3, -1) and (-1, 3), hold the whole view; depth is reversed, 0 is the
// farthest.
@vertex
fn vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2<f32>(f32(index & 1u), f32((index >> 1u) & 1u)) * 4.0 - vec2<f32>(1.0);
    return vec4<f32>(corner, 0.0, 1.0);
}

@fragment
fn fragment(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let direction = pixel_direction(
        position.xy,
        view.main_pass_viewport,
        view.view_from_clip,
        view.world_from_view,
    );
    return vec4<f32>(dithered(sky_colour(direction, frame_light), position.xy, 1.0), 1.0);
}
