// Player prepass fragment (ADR 0043, step CH3c): the depth and normal prepass and the shadow
// pass of the skin material, in place of `StandardMaterial`'s (`bevy_pbr` 0.20.1
// `prepass/prepass.wesl` masks by the glTF texture, the default look). The vertex stage stays
// Bevy's prepass shader, which always outputs the instance index.
//
// A texel no layer of the player's look covers is a hole, discarded here exactly where the main
// pass (`skin.wesl`) discards it, so depth, shadows and outlines follow each look's overlays
// (long hair, a skirt) and never a look the player does not wear. The normal it writes has
// alpha 1: players stay outlined.

import bevy_pbr::prepass::io::{VertexOutput, FragmentOutput};
import bevy_pbr::render::mesh_functions::get_tag;

// The bindings `skin.wesl` reads (`game_client::character::skin_material::SkinExtension`).
@group(constants::MATERIAL_BIND_GROUP) @binding(112)
var skin_layers: texture_2d_array<u32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(114)
var<storage, read> looks: array<u32>;
struct SkinInfo {
    // `layout` is a WGSL reserved word.
    layout_size: vec2<u32>,
    channels: u32,
    fixed_base: u32,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(115)
var<uniform> skin_info: SkinInfo;

// `game_client::character::skin`'s row layout and `game_content::skins`' bound.
const LOOK_WORDS: u32 = 32u;
const LAYERS_AT: u32 = 1u;
const MAX_SKIN_LAYERS: u32 = 8u;

// Whether a layer of the look covers the texel under `uv` (`skin.wesl`'s `skin_texel` has
// alpha 1 exactly there).
fn covered(uv: vec2<f32>, look: u32) -> bool {
    let at = min(vec2<u32>(floor(uv * vec2<f32>(skin_info.layout_size))), skin_info.layout_size - vec2(1u));
    let base = look * LOOK_WORDS;
    let count = min(looks[base], MAX_SKIN_LAYERS);
    for (var slot = 0u; slot < count; slot += 1u) {
        if textureLoad(skin_layers, at, looks[base + LAYERS_AT + slot], 0).a != 0u {
            return true;
        }
    }
    return false;
}

// Discards the fragment where the look has a hole.
fn discard_holes(in: VertexOutput) {
    if !covered(in.uv, get_tag(in.instance_index) >> 16u) {
        discard;
    }
}

@if(PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    @if(MAY_DISCARD)
    discard_holes(in);
    var out: FragmentOutput;
    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION)
    out.frag_depth = in.unclipped_depth;
    @if(NORMAL_PREPASS)
    out.normal = vec4(normalize(in.world_normal) * 0.5 + vec3(0.5), 1.0);
    return out;
}

@if(!PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput) {
    @if(MAY_DISCARD)
    discard_holes(in);
}
