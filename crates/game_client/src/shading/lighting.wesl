// The base rendering's shading (ADR 0044), shared by the terrain (`terrain.wesl`) and the
// characters (`character.wesl`, `skin.wesl`). Imported as `game_client::shading::lighting`
// (the embedded path), in forward fragment shaders. Each material binds its own `ShadingLook`
// uniform at binding 110 (`game_client::shading::lighting::SHADING_LOOK_BINDING`) and its
// held light at binding 111, and calls `shade_lit`.
//
// Plain voxel shading, Minecraft's: colour = albedo × face × AO × light. A fixed brightness
// per face (top 1.0, north and south 0.8, east and west 0.6, bottom 0.5 by default); the
// corner's AO curve; per colour channel the brighter of the sky light and the block light,
// each through Minecraft's level curve, never below `darkness`. No sun, no ambient light, no
// cast shadow, no physically based lighting, no exposure: the result is a display colour in
// linear light (the camera has no tonemapping); the caller applies the fog. Values are made
// safe on the Rust side (`ShadingLook::new`: no NaN).

import bevy_pbr::render::pbr_types::PbrInput;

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
}

// ADR 0042: the local held light (`game_client::shading::held_light::HeldLight`, a
// storage buffer at binding 111 of each material). `color.rgb`: the held block's levels over
// 15 (0: nothing held lights); `origin.xyz`: where it shines from (world blocks).
struct HeldLight {
    color: vec4<f32>,
    origin: vec4<f32>,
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

// Lights a fragment (ADR 0044): `ao` is the corner's AO level (0 fully occluded, 1 open; 1
// where there is none); `light` the cell's red, green and blue block light and its sky light,
// each 0 to 1, interpolated (smooth light, ADR 0042); the held light (`held`) adds to the
// block channels, the brighter wins. Each channel takes the brighter of the sky and the
// blocks, so daylight hides a block that glows, as it should. The material's emissive colour adds on top.
fn shade_lit(
    pbr_input: PbrInput,
    ao: f32,
    light: vec4<f32>,
    look: ShadingLook,
    held: HeldLight,
) -> vec4<f32> {
    let base = pbr_input.material.base_color;
    let held_part = held_light_at(pbr_input.world_position.xyz, held);
    let curve = light_curve(vec4<f32>(max(light.rgb, held_part), light.a));
    let sky = max(curve.a, look.darkness);
    let brightness = max(vec3<f32>(sky), curve.rgb * look.block_light);
    let shade = face_brightness(pbr_input.N, look) * ao_light(ao, look);
    let emissive = pbr_input.material.emissive.rgb * base.a;
    return vec4<f32>(base.rgb * shade * brightness + emissive, base.a);
}
