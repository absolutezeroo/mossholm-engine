// Character fragment shader (step P7, skill `toon-rendering`): every character model, part
// and attached item, drawn with Bevy's `StandardMaterial` data imported from its glTF (base
// colour texture with its NEAREST sampler, alpha mode, unlit flag) and lit by the toon
// lighting shared with the terrain (`game_client::toon::lighting`), so the
// characters' bands match the ground's under every preset (`Pbr` keeps Bevy's PBR look).
//
// Forward fragment only (`game_client::character::material::CharacterExtension`): the vertex
// stage stays Bevy's mesh shader (skinning and morph targets included) and the prepass stays
// `StandardMaterial`'s (`pbr_prepass.wesl`), which writes normal prepass alpha 1, so the toon
// outline post-process keeps outlining characters. Skeleton: Bevy 0.20.1's `pbr.wesl`
// (forward path only: the client does not use the deferred renderer).

import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{alpha_discard, main_pass_post_lighting_processing},
    pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT,
    forward_io::{VertexOutput, FragmentOutput},
};
import bevy_pbr::render::mesh_functions::get_tag;
import game_client::toon::lighting::{HeldLight, ToonLook, toon_shade_lit};

// `game_client::toon::lighting::ToonLook`, at `TOON_LOOK_BINDING` (checked by a test there).
@group(constants::MATERIAL_BIND_GROUP) @binding(110)
var<uniform> toon_look: ToonLook;

// `game_client::toon::held_light::HeldLight`, at `HELD_LIGHT_BINDING` (checked by a test).
@group(constants::MATERIAL_BIND_GROUP) @binding(111)
var<storage, read> held_light: HeldLight;

// ADR 0042: the terrain light of the character's cell, from its mesh's `MeshTag`
// (`game_client::character::light::pack_light`): the low 16 bits are the red, green and
// blue levels, then 15 minus the sky level, 4 bits each, so a mesh without a tag (0) is
// under the open sky; the high 16 bits are left for the palette row.
fn tag_light(tag: u32) -> vec4<f32> {
    let levels = vec4<f32>(
        f32(tag & 15u),
        f32((tag >> 4u) & 15u),
        f32((tag >> 8u) & 15u),
        15.0 - f32((tag >> 12u) & 15u),
    );
    return levels / 15.0;
}

// Character models carry no voxel ambient occlusion: the AO level of an open corner, whose
// light factor is 1 under every curve (`ao_light` in `lighting.wesl`).
const NO_OCCLUSION: f32 = 1.0;

@fragment
fn fragment(
    in: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    // The glTF material's values: base colour times its texture, normal, alpha mode.
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    pbr_input.material.base_color = alpha_discard(
        pbr_input.material.flags,
        pbr_input.material.alpha_cutoff,
        pbr_input.material.base_color,
    );

    var out: FragmentOutput;
    // An unlit glTF material (`KHR_materials_unlit`) stays unlit, as with `StandardMaterial`.
    if (pbr_input.material.flags & STANDARD_MATERIAL_FLAGS_UNLIT_BIT) == 0u {
        let light = tag_light(get_tag(in.instance_index));
        out.color = toon_shade_lit(pbr_input, NO_OCCLUSION, light, toon_look, held_light);
    } else {
        out.color = pbr_input.material.base_color;
    }
    // Fog, alpha premultiplication, and tonemapping when the camera is not HDR.
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
