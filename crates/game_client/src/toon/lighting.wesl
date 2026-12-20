// Toon lighting shared by the terrain (`terrain.wesl`) and the characters
// (`character.wesl`), step P7 (skill `toon-rendering`). Imported as
// `game_client::toon::lighting` (the embedded path), in forward fragment shaders only: it
// calls Bevy's `apply_pbr_lighting`, which does not exist in the prepass. Each material
// binds its own `ToonLook` uniform at binding 110
// (`game_client::toon::lighting::TOON_LOOK_BINDING`) and passes it to `toon_shade`.
//
// Lighting model (toon mode): per directional light, the light amount N·L × shadow (the
// cascaded shadow map, as Bevy's PBR samples it) is quantized into `bands` levels between
// `shadow_threshold` and `light_threshold`, each edge blended over `band_softness` of a
// band. The shadow band is the ambient light times `shadow_tint` on a resaturated albedo
// (cool, never black); each band up adds the sun times `light_tint` (Lambert, in Bevy's light
// units and exposure, so it matches the PBR brightness); a rim brightens silhouettes on the
// lit side. No specular, no environment light. Values are made safe on the Rust side
// (`ToonLook::new`: no NaN, no zero divisor).

import bevy_pbr::render::{
    mesh_types::MESH_FLAGS_SHADOW_RECEIVER_BIT,
    mesh_view_bindings as view_bindings,
    mesh_view_types::DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT,
    pbr_functions::apply_pbr_lighting,
    pbr_types::PbrInput,
    shadows,
};
import bevy_render::maths::PI;

// `game_client::toon::lighting::ToonLook` (same fields, same order: checked by a test there).
struct ToonLook {
    // Multiplies the ambient light in the shadow band (linear rgb, a unused).
    shadow_tint: vec4<f32>,
    // Multiplies the sun's light (linear rgb, a unused).
    light_tint: vec4<f32>,
    // `MODE_PBR` or `MODE_TOON`.
    mode: u32,
    // Light levels from shadow to full light, at least 2.
    bands: f32,
    // Width of a band edge's blend, in bands (0.01 to 1).
    band_softness: f32,
    // Light amounts mapped to the shadow band and to full light (light > shadow).
    shadow_threshold: f32,
    light_threshold: f32,
    // Saturation of the albedo in the shadow band (1 unchanged).
    shadow_saturation: f32,
    // Rim light as a fraction of the sun's light, and its reach in 1 - N·V.
    rim_strength: f32,
    rim_width: f32,
    // AO light factor at a fully occluded corner, and the curve of the levels.
    ao_min: f32,
    ao_exponent: f32,
    // ADR 0042: the albedo factor of full block light, and the light left where neither
    // the sky nor a block lights a surface.
    block_light: f32,
    darkness: f32,
}

// ADR 0042 step L6: the local held light (`game_client::toon::held_light::HeldLight`, a
// storage buffer at binding 111 of each material). `color.rgb`: the held block's levels over
// 15 (0: nothing held lights); `origin.xyz`: where it shines from (world blocks).
struct HeldLight {
    color: vec4<f32>,
    origin: vec4<f32>,
}

// `game_client::toon::ToonLighting::shader_mode` (checked by a test).
const MODE_PBR: u32 = 0u;
const MODE_TOON: u32 = 1u;

// Rec. 709 luminance of a linear colour.
const LUMA: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);

// Light factor of a voxel corner with ambient occlusion `ao` (0 fully occluded, 1 open).
// `max` keeps `pow` away from 0, where WGSL leaves it undefined.
fn ao_light(ao: f32, look: ToonLook) -> f32 {
    return mix(look.ao_min, 1.0, pow(max(ao, 1e-4), look.ao_exponent));
}

// Light amount `x` quantized into `look.bands` levels in [0, 1]: 0 at or below the shadow
// threshold, 1 at or above the light threshold, equal steps between, each step blended over
// `band_softness` of a band around its middle.
fn toon_band(x: f32, look: ToonLook) -> f32 {
    let t = clamp(
        (x - look.shadow_threshold) / (look.light_threshold - look.shadow_threshold),
        0.0,
        1.0,
    );
    let steps = look.bands - 1.0;
    let s = t * steps;
    let level = floor(s);
    let half = 0.5 * look.band_softness;
    let edge = smoothstep(0.5 - half, 0.5 + half, s - level);
    return min((level + edge) / steps, 1.0);
}

// The toon model (see the header) for the PBR input of a fragment. Returns linear colour
// with the view's exposure applied, like `apply_pbr_lighting`.
fn toon_lighting(in: PbrInput, look: ToonLook) -> vec4<f32> {
    let base = in.material.base_color;
    let n = in.N;
    let view_from_world = view_bindings::view.view_from_world;
    // View-space depth, for the shadow cascade (as `apply_pbr_lighting` computes it).
    let view_z = dot(
        vec4<f32>(
            view_from_world[0].z,
            view_from_world[1].z,
            view_from_world[2].z,
            view_from_world[3].z,
        ),
        in.world_position,
    );
    let receives_shadows = (in.flags & MESH_FLAGS_SHADOW_RECEIVER_BIT) != 0u;

    // Sum of each light's colour times its band, and the brightest band.
    var sun = vec3<f32>(0.0);
    var lit = 0.0;
    let count = view_bindings::lights.n_directional_lights;
    for (var i: u32 = 0u; i < count; i = i + 1u) {
        let light = &view_bindings::lights.directional_lights[i];
        var shadow = 1.0;
        if receives_shadows
            && ((*light).flags & DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u {
            shadow = shadows::fetch_directional_shadow(
                i,
                in.world_position,
                in.world_normal,
                view_z,
                in.frag_coord.xy,
            ) * in.directional_shadow_factor;
        }
        let amount = max(dot(n, (*light).direction_to_light), 0.0) * shadow;
        let band = toon_band(amount, look);
        sun += (*light).color.rgb * band;
        lit = max(lit, band);
    }

    // Shadow side: the ambient light, tinted, on a resaturated albedo; lit side: the albedo.
    let ambient = view_bindings::lights.ambient_color.rgb;
    let luma = dot(base.rgb, LUMA);
    let shadow_albedo = max(mix(vec3<f32>(luma), base.rgb, look.shadow_saturation), vec3<f32>(0.0));
    let ambient_part = mix(shadow_albedo * look.shadow_tint.rgb, base.rgb, lit) * ambient;
    // Lambert diffuse in Bevy's units: a directional light's `color` holds its illuminance.
    let sun_part = base.rgb * sun * look.light_tint.rgb / PI;
    // Rim: the silhouette of a surface seen edge-on, on its lit side only.
    let fresnel = 1.0 - clamp(dot(n, in.V), 0.0, 1.0);
    let rim = smoothstep(1.0 - look.rim_width, 1.0, fresnel) * look.rim_strength;

    let exposure = view_bindings::view.exposure;
    let emissive = in.material.emissive.rgb * base.a * mix(1.0, exposure, in.material.emissive.a);
    let color = (ambient_part + sun_part * (1.0 + rim)) * exposure + emissive;
    return vec4<f32>(color, base.a);
}

// Lights a fragment: the AO curve on the albedo, then Bevy's PBR lighting (`MODE_PBR`, the
// look before P7) or the toon model. `ao` is the corner's AO level (0 fully occluded, 1
// open; 1 where there is none). The caller then applies fog and tonemapping
// (`main_pass_post_lighting_processing`) with its own, unmodified `pbr_input`.
fn toon_shade(pbr_input: PbrInput, ao: f32, look: ToonLook) -> vec4<f32> {
    var occluded = pbr_input;
    let base = occluded.material.base_color;
    occluded.material.base_color = vec4<f32>(base.rgb * ao_light(ao, look), base.a);
    if look.mode == MODE_PBR {
        return apply_pbr_lighting(occluded);
    }
    return toon_lighting(occluded, look);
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

// `toon_shade` lit by the voxel light of the fragment (ADR 0042): `light` is the cell's red,
// green and blue block light and its sky light, each 0 to 1, interpolated (smooth light);
// the local held light (`held`, step L6) adds to the block channels, the brighter wins.
// The sun and ambient reach a surface only as far as the sky does (a cave far from any
// opening keeps `look.darkness` of them), and a block's light lights the albedo in its own
// colour; each channel takes the brighter of the two, so daylight hides a torch as it should.
fn toon_shade_lit(
    pbr_input: PbrInput,
    ao: f32,
    light: vec4<f32>,
    look: ToonLook,
    held: HeldLight,
) -> vec4<f32> {
    let daylit = toon_shade(pbr_input, ao, look);
    let held_part = held_light_at(pbr_input.world_position.xyz, held);
    let curve = light_curve(vec4<f32>(max(light.rgb, held_part), light.a));
    let albedo = pbr_input.material.base_color.rgb * ao_light(ao, look);
    let from_sky = daylit.rgb * max(curve.a, look.darkness);
    let from_blocks = albedo * curve.rgb * look.block_light;
    return vec4<f32>(max(from_sky, from_blocks), daylit.a);
}
