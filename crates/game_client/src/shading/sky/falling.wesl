// What falls from the sky (ADR 0081): strips that show a part of a picture going down, and square rings
// where it lands, lit by the open sky they are under. They fade out at the end of their reach.
//
// The forward fragment (`game_client::shading::sky::falling::FallingMaterial`): the vertex stage stays
// Bevy's mesh shader; no prepass, no shadow pass. The colour is multiplied by its alpha.

import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    mesh_view_bindings as view_bindings,
};
import game_client::shading::frame_light::FrameLight;
import game_client::shading::sky::objects::SkyObjects;

@group(constants::MATERIAL_BIND_GROUP) @binding(0)
var<storage, read> frame_light: FrameLight;
@group(constants::MATERIAL_BIND_GROUP) @binding(1)
var<storage, read> objects: SkyObjects;
@group(constants::MATERIAL_BIND_GROUP) @binding(2)
var images: texture_2d_array<f32>;

const TURN: f32 = 6.2831855;
// The kinds past it are the landings of those before (`falling.rs`).
const FALLING: u32 = 8u;
// The seconds a sway takes, and the landings a second on a cell: whole numbers of each in 1024
// seconds, where the clock begins again.
const SWAY_S: f32 = 4.0;
const LANDINGS: f32 = 1.5;

// How much of a ring that grows then goes is at `place` of its cell, on a grid of 16.
fn landing(place: vec2<f32>, phase: f32) -> f32 {
    let time = objects.falling_shape.y * LANDINGS + phase * 7.0;
    let life = fract(time);
    // Somewhere else each time.
    let center = fract(vec2<f32>(phase, phase * 7.31) + floor(time) * vec2<f32>(0.7549, 0.5698));
    let dot_place = (floor(place * 16.0) + vec2<f32>(0.5)) / 16.0;
    let away = abs(dot_place - mix(vec2<f32>(0.2), vec2<f32>(0.8), center));
    let far = max(away.x, away.y);
    let size = mix(0.04, 0.16, life);
    let ring = step(far, size) * step(size - 0.07, far);
    return ring * (1.0 - life) * 0.5;
}

@fragment
fn fragment(mesh: VertexOutput) -> FragmentOutput {
    let number = u32(mesh.uv_b.x + 0.5);
    let phase = mesh.uv_b.y;
    let fall = objects.falling[number % FALLING];
    var color = vec4<f32>(1.0);
    if number >= FALLING {
        color.a = landing(mesh.uv, phase);
    } else {
        let sway = fall.motion.x * sin(TURN * (objects.falling_shape.y / SWAY_S + phase));
        let place = fract(vec2<f32>(mesh.uv.x + sway, mesh.uv.y - fall.image.z));
        let texel = min(floor(place * fall.image.y), vec2<f32>(fall.image.y - 1.0));
        color = textureLoad(images, vec2<i32>(texel), i32(fall.image.x), 0);
    }
    let eye = view_bindings::view.world_position.xz;
    let reach = objects.falling_shape.x;
    let near = 1.0 - smoothstep(reach * 0.6, reach, distance(eye, mesh.world_position.xz));
    let alpha = color.a * fall.image.w * near;
    if alpha <= 0.0 {
        discard;
    }
    var out: FragmentOutput;
    out.color = vec4<f32>(color.rgb * frame_light.sky_light.rgb * alpha, alpha);
    return out;
}
