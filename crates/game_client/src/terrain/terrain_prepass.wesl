// Terrain prepass fragment (ADR 0022 stage D, amendment of 2026-12-20): the depth and normal
// prepass and the shadow pass of both terrain materials, in place of Bevy's
// (`bevy_pbr` 0.20.1 `render/pbr_prepass.wesl`, which samples `StandardMaterial`'s base colour
// texture, not the block texture array). The vertex stage stays Bevy's prepass shader.
//
// - Opaque terrain (no `MAY_DISCARD`): Bevy runs a fragment only for the normal prepass (the
//   toon outlines); it writes the face's normal, alpha 1, as Bevy's does.
// - Cutout terrain (`AlphaMode::Mask`, `MAY_DISCARD`: leaves): a texel past the cutoff is a
//   hole, discarded here as the main pass discards it, so the depth holds only the leaves'
//   solid texels; the texture is turned as the main pass turns it (`block_uv.wesl`), which
//   needs the face's normal: in the shadow pass (no normal) the texture stays unturned, a
//   shadow's few texels shifting where a leaf is turned. The normal it writes has alpha 0: the
//   outline pass draws no line inside the leaves (every hole would be an edge).

import bevy_pbr::prepass::io::{VertexOutput, FragmentOutput};
import game_client::terrain::block_uv::{face_turns, turn};

@group(constants::MATERIAL_BIND_GROUP) @binding(100)
var block_textures: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(101)
var block_sampler: sampler;

// `material::CUTOUT_ALPHA_CUTOFF`, the cutout material's `AlphaMode::Mask` (checked by a test).
const ALPHA_CUTOFF: f32 = 0.5;

// Discards the fragment where the cutout texture has a hole.
fn discard_holes(in: VertexOutput) {
    let ddx = dpdx(in.uv);
    let ddy = dpdy(in.uv);
    let layer = u32(round(in.uv_b.x));
    let flags = u32(round(in.uv_b.y));
    let in_block = fract(in.uv);
    var turns = 0u;
    @if(NORMAL_PREPASS_OR_DEFERRED_PREPASS)
    turns = face_turns(in.world_position.xyz, in.world_normal, in_block, flags);
    let uv = select(in.uv, turn(in_block - 0.5, turns) + 0.5, turns != 0u);
    let alpha = textureSampleGrad(
        block_textures,
        block_sampler,
        uv,
        layer,
        turn(ddx, turns),
        turn(ddy, turns),
    ).a;
    if alpha < ALPHA_CUTOFF {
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
    // Alpha 0 on cutout faces: no outline inside the leaves.
    var outlined = 1.0;
    @if(MAY_DISCARD)
    outlined = 0.0;
    @if(NORMAL_PREPASS)
    out.normal = vec4(normalize(in.world_normal) * 0.5 + vec3(0.5), outlined);
    return out;
}

@if(!PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput) {
    @if(MAY_DISCARD)
    discard_holes(in);
}
