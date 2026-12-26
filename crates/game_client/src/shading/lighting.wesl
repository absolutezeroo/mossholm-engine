// The base rendering's shading (ADR 0044), shared by the terrain (`terrain.wesl`) and the
// characters (`character.wesl`, `skin.wesl`). Imported as `game_client::shading::lighting`
// (the embedded path), in forward fragment shaders. Each material binds its own `ShadingLook`
// uniform at binding 110 (`game_client::shading::lighting::SHADING_LOOK_BINDING`) and the
// `FrameLight` they all share at binding 111 (`frame_light.wesl`), and calls `shade_lit`.
//
// Plain voxel shading, Minecraft's: colour = albedo × face × AO × light. A fixed brightness
// per face (top 1.0, north and south 0.8, east and west 0.6, bottom 0.5 by default); the
// corner's AO curve; per colour channel the brighter of the sky light and the block light,
// each through Minecraft's level curve, the sky's then times what the hour makes of it, never
// below `darkness`, then lifted as the player chose (`brightened`). No sun, no ambient light, no
// cast shadow, no physically based lighting, no exposure: the result is a display colour in
// linear light (the camera has no tonemapping); the caller ends with `with_fog`. Values are made
// safe on the Rust side (`ShadingLook::new`: no NaN).

import bevy_pbr::render::{
    mesh_view_bindings as view_bindings,
    mesh_view_types,
    pbr_functions::main_pass_post_lighting_processing,
    pbr_types::{PbrInput, STANDARD_MATERIAL_FLAGS_FOG_ENABLED_BIT},
};
import game_client::shading::frame_light::{
    FrameLight, HeldLight, dithered, pixel_direction, sky_colour,
};

// `game_client::shading::lighting::ShadingLook` (same fields, same order: checked by a test).
struct ShadingLook {
    // Brightness of a face looking up, along Z, along X, and down.
    top: f32,
    north_south: f32,
    east_west: f32,
    bottom: f32,
    // AO light factor at a fully occluded corner, and the curve of the levels.
    ao_min: f32,
    ao_exponent: f32,
    // ADR 0042: the albedo factor of full block light, and the light left where neither the
    // sky nor a block lights a surface.
    block_light: f32,
    darkness: f32,
    // What shows through a fluid of the far view where its bottom is not known (a grey, linear).
    far_bottom: f32,
    // How bright a hole drawn closed is, against the texels around it.
    hole_light: f32,
    // How much the player has what is dark lifted, 0 to 1.
    brightness: f32,
}

// Light factor of a voxel corner with ambient occlusion `ao` (0 fully occluded, 1 open).
// `max` keeps `pow` away from 0, where WGSL leaves it undefined.
fn ao_light(ao: f32, look: ShadingLook) -> f32 {
    return mix(look.ao_min, 1.0, pow(max(ao, 1e-4), look.ao_exponent));
}

// The brightness of a surface facing `normal`: each axis's face brightness weighted by the
// normal's squared component along it (they sum to 1), so a voxel face takes its own value
// and a slanted one (a character's) blends the faces it leans towards.
fn face_brightness(normal: vec3<f32>, look: ShadingLook) -> f32 {
    let n = normalize(normal);
    let w = n * n;
    let vertical = select(look.bottom, look.top, n.y > 0.0);
    return w.x * look.east_west + w.y * vertical + w.z * look.north_south;
}

// ADR 0042: the brightness of a light level `level` (0 dark to 1 at level 15), Minecraft's
// curve: each level down dims the light by more than the last, 0.2 at half the levels.
fn light_curve(level: vec4<f32>) -> vec4<f32> {
    let clamped = clamp(level, vec4<f32>(0.0), vec4<f32>(1.0));
    return clamped / (vec4<f32>(4.0) - 3.0 * clamped);
}

// The held light at `position`: one level less per block of distance from its origin, in
// each channel, as a block's light (walls are not seen).
fn held_light_at(position: vec3<f32>, held: HeldLight) -> vec3<f32> {
    let reach = held.color.rgb * 15.0 - vec3<f32>(distance(position, held.origin.xyz));
    return clamp(reach / 15.0, vec3<f32>(0.0), vec3<f32>(1.0));
}

// `light` as the player chose to see it: what is dark is lifted, most where it is darkest, full light
// stays as it is, and at 0 nothing changes. Never less than `light`, which a strong block may take
// past 1.
fn brightened(light: vec3<f32>, look: ShadingLook) -> vec3<f32> {
    let missing = vec3<f32>(1.0) - clamp(light, vec3<f32>(0.0), vec3<f32>(1.0));
    let lifted = max(vec3<f32>(1.0) - missing * missing * missing * missing, light);
    return light * (1.0 - look.brightness) + lifted * look.brightness;
}

// The light a surface at `position` gets, whatever way it faces: `light` as `shade_lit` has it.
fn brightness_at(
    position: vec3<f32>,
    light: vec4<f32>,
    look: ShadingLook,
    frame: FrameLight,
) -> vec3<f32> {
    let held_part = held_light_at(position, frame.held);
    let curve = light_curve(vec4<f32>(max(light.rgb, held_part), light.a));
    let sky = curve.a * frame.sky_light.rgb;
    let light_there = max(max(sky, curve.rgb * look.block_light), vec3<f32>(look.darkness));
    return brightened(light_there, look);
}

// Lights a fragment (ADR 0044): `ao` is the corner's AO level (0 fully occluded, 1 open; 1
// where there is none); `light` the cell's red, green and blue block light and its sky light,
// each 0 to 1, interpolated (smooth light, ADR 0042); the held light adds to the block channels,
// the brighter wins. The sky's light is multiplied after its curve (ADR 0080), so that a shade
// under an overhang keeps its shape at any hour, and the blocks' light keeps its strength at
// night. Each channel takes the brighter of the two, so daylight hides a block that glows, as it
// should. The material's emissive colour adds on top.
fn shade_lit(
    pbr_input: PbrInput,
    ao: f32,
    light: vec4<f32>,
    look: ShadingLook,
    frame: FrameLight,
) -> vec4<f32> {
    let base = pbr_input.material.base_color;
    let brightness = brightness_at(pbr_input.world_position.xyz, light, look, frame);
    let shade = face_brightness(pbr_input.N, look) * ao_light(ao, look);
    let emissive = pbr_input.material.emissive.rgb * base.a;
    return vec4<f32>(base.rgb * shade * brightness + emissive, base.a);
}

// How much of what is at `position` the fog hides, 0 to 1. The fog's range is the camera's
// `DistanceFog`, which `game_client::shading::fog` fits to the view distance.
fn fog_hides(position: vec3<f32>) -> f32 {
    var hidden = 0.0;
    @if(DISTANCE_FOG)
    if (view_bindings::fog.mode == mesh_view_types::FOG_MODE_LINEAR) {
        let start = view_bindings::fog.be.x;
        let end = view_bindings::fog.be.y;
        let away = distance(view_bindings::view.world_position.xyz, position);
        hidden = 1.0 - clamp((end - away) / max(end - start, 1e-4), 0.0, 1.0);
    }
    return hidden;
}

// `color` under the fog that hides `hidden` of it, at the pixel `position`: its colour is the sky's in
// the direction of the pixel, so that what the fog hides wholly takes the colour of the sky behind it.
fn under_fog(color: vec3<f32>, position: vec2<f32>, hidden: f32, frame: FrameLight) -> vec3<f32> {
    let direction = pixel_direction(
        position,
        view_bindings::view.main_pass_viewport,
        view_bindings::view.view_from_clip,
        view_bindings::view.world_from_view,
    );
    return dithered(mix(color, sky_colour(direction, frame), hidden), position, hidden);
}

// The end of every lit shader (ADR 0080): the fog over `color`, then what Bevy does last (the
// alpha's premultiplication). A pixel no fog reaches is left as it is, without noise.
fn with_fog(pbr_input: PbrInput, color: vec4<f32>, frame: FrameLight) -> vec4<f32> {
    var rest = pbr_input;
    var fogged = color;
    @if(DISTANCE_FOG)
    if ((pbr_input.material.flags & STANDARD_MATERIAL_FLAGS_FOG_ENABLED_BIT) != 0u
        && view_bindings::fog.mode == mesh_view_types::FOG_MODE_LINEAR) {
        let hidden = fog_hides(pbr_input.world_position.xyz);
        if (hidden > 0.0) {
            let position = pbr_input.frag_coord.xy;
            fogged = vec4<f32>(under_fog(color.rgb, position, hidden, frame), color.a);
        }
        // Done: Bevy's would add one colour over it.
        rest.material.flags = rest.material.flags & ~STANDARD_MATERIAL_FLAGS_FOG_ENABLED_BIT;
    }
    return main_pass_post_lighting_processing(rest, fogged);
}
