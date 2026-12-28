// The picture of the world for its row in Solo (`game_client::world_picture`): the view, cut to the
// shape of the picture and made small.

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;

@group(0) @binding(0) var view: texture_2d<f32>;
@group(0) @binding(1) var view_sampler: sampler;
// The part of the view shown: its corner, then its size, as shares of it.
@group(0) @binding(2) var<uniform> part: vec4<f32>;

// Each side of the square of places read for a pixel. Each is the mean of four pixels of the view, so none is
// left out of a view up to eight times as large as the picture.
const SIDE: i32 = 4;

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let middle = part.xy + in.uv * part.zw;
    let pixel = fwidth(in.uv) * part.zw;
    var sum = vec3<f32>(0.0);
    for (var y = 0; y < SIDE; y++) {
        for (var x = 0; x < SIDE; x++) {
            let place = (vec2<f32>(f32(x), f32(y)) + 0.5) / f32(SIDE) - 0.5;
            sum += textureSampleLevel(view, view_sampler, middle + place * pixel, 0.0).rgb;
        }
    }
    return vec4<f32>(sum / f32(SIDE * SIDE), 1.0);
}
