// Player fragment shader (ADR 0043, step CH3b): the body shape's boxes, their texels composited
// from the player's look (its skin layers from the top down, each texel's shade on the ramp its
// channel code names) and lit by the toon lighting shared with the terrain
// (`game_client::toon::lighting`). Mirrors `game_client::character::skin::SkinData::texel`,
// which the tests hold equal to `game_content::composite_texel`.
//
// The forward fragment (`game_client::character::skin_material::SkinExtension`): the vertex
// stage stays Bevy's mesh shader; the depth, normal and shadow passes run `skin_prepass.wesl`,
// which discards exactly the texels this one discards (step CH3c).

import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::main_pass_post_lighting_processing,
    forward_io::{VertexOutput, FragmentOutput},
};
import bevy_pbr::render::mesh_functions::get_tag;
import game_client::toon::lighting::{HeldLight, ToonLook, toon_shade_lit};

// `game_client::toon::lighting::ToonLook`, at `TOON_LOOK_BINDING` (checked by a test there).
@group(constants::MATERIAL_BIND_GROUP) @binding(110)
var<uniform> toon_look: ToonLook;

// `game_client::toon::held_light::HeldLight`, at `HELD_LIGHT_BINDING`.
@group(constants::MATERIAL_BIND_GROUP) @binding(111)
var<storage, read> held_light: HeldLight;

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
const LOOK_WORDS: u32 = 32u;
const LAYERS_AT: u32 = 1u;
const ROWS_AT: u32 = 9u;
const RAMP_LAST: u32 = 7u;
const MAX_SKIN_LAYERS: u32 = 8u;

// The colour of the look's texel under `uv`, alpha 0 where no layer covers it.
fn skin_texel(uv: vec2<f32>, look: u32) -> vec4<f32> {
    let at = min(vec2<u32>(floor(uv * vec2<f32>(skin_info.layout_size))), skin_info.layout_size - vec2(1u));
    let base = look * LOOK_WORDS;
    var slot = min(looks[base], MAX_SKIN_LAYERS);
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
    let skin = skin_texel(in.uv, tag >> 16u);
    if skin.a < 0.5 {
        discard;
    }
    pbr_input.material.base_color = skin;

    var out: FragmentOutput;
    let light = tag_light(tag);
    out.color = toon_shade_lit(pbr_input, NO_OCCLUSION, light, toon_look, held_light);
    // Fog, alpha premultiplication, and tonemapping when the camera is not HDR.
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
