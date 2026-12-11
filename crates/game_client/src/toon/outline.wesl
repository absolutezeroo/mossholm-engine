// Toon outline post-process (`game_client::toon::outline`, step P7): a full-screen pass over
// the main colour that darkens silhouettes and creases found in the prepass depth and normals.
// Bindings and the `MULTISAMPLED` def come from `outline/render.rs` (the prepass textures
// have the camera's MSAA sample count; sample 0 is read). Patterned on Bevy 0.20.1's
// `bevy_post_process` motion blur shader.
//
// - Silhouette: Bevy's depth is infinite reverse-Z, `near / view depth`, which is affine in
//   screen space across any plane, so its second difference along x or y is zero on a plane
//   whatever the viewing angle (no false lines on ground seen edge-on). Relative to this
//   pixel's depth it is about `z / z_far - 1` where the background beside it is at view depth
//   `z_far`: below `-depth_threshold`, this pixel is in front of a farther surface, and
//   gets the line (lines hug the near object, never the background).
// - Crease: a neighbour no nearer than this pixel whose normal is more than
//   `normal_threshold` (a cosine) apart: block edges and steps, one pixel side only.
// - The sky (depth 0) and pixels whose normal alpha is 0 (a prepass may mark them; none does
//   today) get no line; lines fade out with the view depth before `fade_end`.

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;

// `game_client::toon::outline::OutlineUniform` (same fields, same order: checked by a test).
struct OutlineUniform {
    // Linear rgb, a = opacity.
    color: vec4<f32>,
    // Neighbour offset in pixels (a whole number, at least 1).
    thickness: f32,
    depth_threshold: f32,
    normal_threshold: f32,
    // Camera near plane: view depth = near / depth.
    near: f32,
    // Lines are gone at `fade_end` blocks, fading over the `1 / fade_inv_band` before.
    fade_end: f32,
    fade_inv_band: f32,
}

@group(0) @binding(0) var screen_texture: texture_2d<f32>;
@group(0) @binding(1) var screen_sampler: sampler;
@group(0) @binding(2) var<uniform> outline: OutlineUniform;
@if(MULTISAMPLED) {
@group(0) @binding(3) var depth_texture: texture_multisampled_2d<f32>;
@group(0) @binding(4) var normal_texture: texture_multisampled_2d<f32>;
}
@else {
@group(0) @binding(3) var depth_texture: texture_2d<f32>;
@group(0) @binding(4) var normal_texture: texture_2d<f32>;
}

// The last index read is the sample (multisampled) or the mip level (single-sampled): 0 for
// both.
fn depth_at(pixel: vec2<i32>, size: vec2<i32>) -> f32 {
    return textureLoad(depth_texture, clamp(pixel, vec2<i32>(0), size - 1), 0).x;
}

fn normal_at(pixel: vec2<i32>, size: vec2<i32>) -> vec4<f32> {
    return textureLoad(normal_texture, clamp(pixel, vec2<i32>(0), size - 1), 0);
}

// 1 where `pixel` lies in front of a farther surface along `offset` (either side).
fn silhouette(pixel: vec2<i32>, offset: vec2<i32>, depth: f32, size: vec2<i32>) -> f32 {
    let a = depth_at(pixel + offset, size);
    let b = depth_at(pixel - offset, size);
    let second_difference = (a + b - 2.0 * depth) / depth;
    return step(outline.depth_threshold, -second_difference);
}

// 1 where the neighbour at `offset` is no nearer than `pixel`, outlinable, and turned more
// than the threshold away from `normal`.
fn crease(pixel: vec2<i32>, offset: vec2<i32>, depth: f32, normal: vec3<f32>, size: vec2<i32>) -> f32 {
    let other = normal_at(pixel + offset, size);
    let other_depth = depth_at(pixel + offset, size);
    let usable = other.a >= 0.5 && other_depth > 0.0 && other_depth <= depth;
    let turned = dot(normal, other.xyz * 2.0 - 1.0) < outline.normal_threshold;
    return select(0.0, 1.0, usable && turned);
}

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    // Sampled first, in uniform control flow.
    let color = textureSample(screen_texture, screen_sampler, in.uv);
    let size = vec2<i32>(textureDimensions(depth_texture));
    let pixel = vec2<i32>(in.position.xy);
    let depth = depth_at(pixel, size);
    let here = normal_at(pixel, size);
    if depth <= 0.0 || here.a < 0.5 {
        return color;
    }
    let normal = here.xyz * 2.0 - 1.0;
    let t = i32(outline.thickness);
    let x = vec2<i32>(t, 0);
    let y = vec2<i32>(0, t);
    let edge = max(
        max(silhouette(pixel, x, depth, size), silhouette(pixel, y, depth, size)),
        max(
            max(crease(pixel, x, depth, normal, size), crease(pixel, -x, depth, normal, size)),
            max(crease(pixel, y, depth, normal, size), crease(pixel, -y, depth, normal, size)),
        ),
    );
    let view_depth = outline.near / depth;
    let fade = clamp((outline.fade_end - view_depth) * outline.fade_inv_band, 0.0, 1.0);
    let alpha = edge * fade * outline.color.a;
    return vec4<f32>(mix(color.rgb, outline.color.rgb, alpha), color.a);
}
