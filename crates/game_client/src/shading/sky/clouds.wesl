// Clouds (ADR 0080): boxes of one colour, brighter from above than from below, which fade in the
// sky behind them as they get far. They take neither the land's fog, which hides what is near when
// little is drawn, nor a light of their own: `game_client::skies` says their colour each frame.
//
// The forward fragment (`game_client::shading::sky::clouds::CloudMaterial`): the vertex stage stays
// Bevy's mesh shader; no prepass, no shadow pass.

import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    mesh_view_bindings as view_bindings,
};
import game_client::shading::frame_light::{FrameLight, dithered, pixel_direction, sky_colour};
import game_client::shading::sky::objects::SkyObjects;

@group(constants::MATERIAL_BIND_GROUP) @binding(0)
var<storage, read> frame_light: FrameLight;
@group(constants::MATERIAL_BIND_GROUP) @binding(1)
var<storage, read> objects: SkyObjects;

@fragment
fn fragment(mesh: VertexOutput) -> FragmentOutput {
    let eye = view_bindings::view.world_position.xyz;
    let away = distance(eye, mesh.world_position.xyz);
    let hidden = smoothstep(objects.cloud_fade.x, objects.cloud_fade.y, away);
    if hidden >= 1.0 {
        discard;
    }
    // A face that lies flat is seen from below or from above, whichever it is: a sheet has one.
    let flat_face = abs(mesh.world_normal.y) > 0.5;
    let under = objects.cloud_fade.z;
    let from_below = select(1.0, under, eye.y < mesh.world_position.y);
    let brightness = select(mix(under, 1.0, 0.5), from_below, flat_face);

    let direction = pixel_direction(
        mesh.position.xy,
        view_bindings::view.main_pass_viewport,
        view_bindings::view.view_from_clip,
        view_bindings::view.world_from_view,
    );
    let sky = sky_colour(direction, frame_light);
    let seen = objects.cloud_color.a * (1.0 - hidden);
    let color = mix(sky, objects.cloud_color.rgb * brightness, seen);
    var out: FragmentOutput;
    out.color = vec4<f32>(dithered(color, mesh.position.xy, 1.0), 1.0);
    return out;
}
