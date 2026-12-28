// Player fragment shader (ADR 0043): the body shape's boxes, their texels composited
// from the player's look (its skin layers from the top down, each texel's shade on the ramp its
// channel code names) and lit by the shading shared with the terrain
// (`game_client::shading::lighting`, ADR 0044). Mirrors `game_client::character::skin::SkinData::texel`,
// which the tests hold equal to `game_content::composite_texel`.
//
// The forward fragment (`game_client::character::skin_material::SkinExtension`): the vertex
// stage stays Bevy's mesh shader; no prepass, no shadow pass (ADR 0044).

import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{VertexOutput, FragmentOutput},
};
import bevy_pbr::render::mesh_functions::get_tag;
import game_client::shading::frame_light::{TintedFrame, with_tint};
import game_client::shading::lighting::{ShadingLook, shade_lit, with_fog};

// `game_client::shading::lighting::ShadingLook`, at `SHADING_LOOK_BINDING` (checked by a test there).
@group(constants::MATERIAL_BIND_GROUP) @binding(110)
var<uniform> shading_look: ShadingLook;

// `game_client::shading::frame_light::contents`, at `FRAME_LIGHT_BINDING`.
@group(constants::MATERIAL_BIND_GROUP) @binding(111)
var<storage, read> frame: TintedFrame;

// Every skin layer of the shape: (shade, channel code, 0, coverage) as integers.
@group(constants::MATERIAL_BIND_GROUP) @binding(112)
var skin_layers: texture_2d_array<u32>;

// One ramp per row, `RAMP_LAST + 1` texels wide.
@group(constants::MATERIAL_BIND_GROUP) @binding(113)
var skin_ramps: texture_2d<f32>;

// The looks' rows: the layer count, the layers in draw order, the ramp row of each channel.
@group(constants::MATERIAL_BIND_GROUP) @binding(114)
var<storage, read> looks: array<u32>;

// `game_client::character::skin_material::SkinInfo`.
struct SkinInfo {
    // `layout` is a WGSL reserved word.
    layout_size: vec2<u32>,
    channels: u32,
    fixed_base: u32,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(115)
var<uniform> skin_info: SkinInfo;

// `game_client::character::skin`'s row layout and `game_content::skins`' bounds.
const LOOK_WORDS: u32 = 64u;
const LAYERS_AT: u32 = 1u;
const ROWS_AT: u32 = 16u;
const RAMP_LAST: u32 = 7u;
const MAX_DRAWN_LAYERS: u32 = 15u;

// The colour of the look's texel under `uv`, alpha 0 where no layer covers it.
fn skin_texel(uv: vec2<f32>, look: u32) -> vec4<f32> {
    let at = min(vec2<u32>(floor(uv * vec2<f32>(skin_info.layout_size))), skin_info.layout_size - vec2(1u));
    let base = look * LOOK_WORDS;
    var slot = min(looks[base], MAX_DRAWN_LAYERS);
    loop {
        if slot == 0u {
            break;
        }
        slot -= 1u;
        let texel = textureLoad(skin_layers, at, looks[base + LAYERS_AT + slot], 0);
        if texel.a == 0u {
            continue;
        }
        let code = texel.g;
        var row = skin_info.fixed_base + code - skin_info.channels;
        if code < skin_info.channels {
            row = looks[base + ROWS_AT + code];
        }
        let index = (texel.r * RAMP_LAST + 127u) / 255u;
        return vec4(textureLoad(skin_ramps, vec2(index, row), 0).rgb, 1.0);
    }
    return vec4(0.0);
}

// ADR 0042: the terrain light of the character's cell, in the low 16 bits of its mesh's
// `MeshTag` (`game_client::character::light::pack_light`): red, green, blue, then 15 minus the
// sky, 4 bits each.
fn tag_light(tag: u32) -> vec4<f32> {
    let levels = vec4<f32>(
        f32(tag & 15u),
        f32((tag >> 4u) & 15u),
        f32((tag >> 8u) & 15u),
        15.0 - f32((tag >> 12u) & 15u),
    );
    return levels / 15.0;
}

// Boxes carry no voxel ambient occlusion: the AO level of an open corner.
const NO_OCCLUSION: f32 = 1.0;

@fragment
fn fragment(
    in: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    let tag = get_tag(in.instance_index);
    let skin = skin_texel(in.uv, tag >> 21u);
    if skin.a < 0.5 {
        discard;
    }
    // Before the light: a tinted player is dark in the dark.
    pbr_input.material.base_color = with_tint(skin, frame.tints[(tag >> 16u) & 31u]);

    var out: FragmentOutput;
    let light = tag_light(tag);
    let frame_light = frame.light;
    out.color = shade_lit(pbr_input, NO_OCCLUSION, light, shading_look, frame_light);
    // Fog and alpha premultiplication (the camera has no tonemapping, ADR 0044).
    out.color = with_fog(pbr_input, out.color, frame_light);
    return out;
}
