//! The players' material (ADR 0043, step CH3b of `docs/specs/characters.md`): Bevy's
//! `StandardMaterial` as the glTF loader imports it from the body shape's model (normals,
//! alpha mask, its texture for the depth prepass and shadows), extended with the skin data
//! `character::skin` builds and lit by the embedded `skin.wesl` through `toon_shade_lit`.
//!
//! **One material per body shape, never per player**: a player's look is a row of the
//! [`SkinLooks`] storage buffer, named by the high 16 bits of its meshes' `MeshTag` (the low 16
//! carry the terrain light, `light::pack_light`), so every player's draws batch.

use bevy::{
    asset::{RenderAssetUsages, embedded_asset},
    pbr::{ExtendedMaterial, MaterialExtension},
    prelude::*,
    render::{
        render_resource::{
            AsBindGroup, Extent3d, ShaderType, TextureDimension, TextureFormat,
            TextureViewDescriptor, TextureViewDimension,
        },
        storage::ShaderBuffer,
    },
    shader::ShaderRef,
};

use super::skin::{LookRow, SkinData};
use crate::toon::ToonLook;
use game_content::RAMP_LEN;

/// `skin.wesl`, embedded in the binary like the other shaders (engine code, not pack content).
const SHADER: &str = "embedded://game_client/character/skin.wesl";
/// `skin_prepass.wesl`: the depth, normal and shadow passes, masked by each look's coverage.
const PREPASS_SHADER: &str = "embedded://game_client/character/skin_prepass.wesl";

pub type SkinMaterial = ExtendedMaterial<StandardMaterial, SkinExtension>;

/// What `skin.wesl` reads besides the glTF material: the toon look (110) and held light (111)
/// shared with every toon material, the shape's layers (112), the ramp table (113), the looks
/// (114) and the shape's numbers (115).
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct SkinExtension {
    /// Written by `toon::lighting::sync_materials` when the settings change.
    #[uniform(110)]
    pub toon: ToonLook,
    /// The local held light (ADR 0042 step L6), shared with the other toon materials.
    #[storage(111, read_only)]
    pub held_light: Handle<ShaderBuffer>,
    /// Every layer of the shape, one per array layer, RGBA8 integers (shade, channel code, 0,
    /// coverage): read with `textureLoad`, never filtered.
    #[texture(112, dimension = "2d_array", sample_type = "u_int")]
    pub layers: Handle<Image>,
    /// One ramp per row, [`RAMP_LEN`] texels wide, sRGB.
    #[texture(113)]
    pub ramps: Handle<Image>,
    /// The looks' rows, [`super::skin::LOOK_WORDS`] words each.
    #[storage(114, read_only)]
    pub looks: Handle<ShaderBuffer>,
    #[uniform(115)]
    pub info: SkinInfo,
}

/// The shape's numbers, mirrored by `SkinInfo` in `skin.wesl`.
#[derive(ShaderType, Reflect, Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkinInfo {
    /// The skin layout, in texels.
    pub layout_size: UVec2,
    /// Player channels: texel codes below it read the look's rows.
    pub channels: u32,
    /// The ramp table's first fixed row.
    pub fixed_base: u32,
}

impl MaterialExtension for SkinExtension {
    fn fragment_shader() -> ShaderRef {
        SHADER.into()
    }

    /// The prepass and shadow fragment: a texel no layer of the look covers is discarded as
    /// the main pass discards it (step CH3c), never by the glTF texture's alpha.
    fn prepass_fragment_shader() -> ShaderRef {
        PREPASS_SHADER.into()
    }
}

/// The players' material and its looks buffer.
#[derive(Resource, Debug)]
pub struct SkinLooks {
    pub material: Handle<SkinMaterial>,
    #[expect(
        dead_code,
        reason = "rows are added per player with the appearance, step CH4"
    )]
    pub buffer: Handle<ShaderBuffer>,
    /// The rows written in the buffer; row 0 is the default look.
    #[expect(
        dead_code,
        reason = "rows are added per player with the appearance, step CH4"
    )]
    pub rows: Vec<LookRow>,
}

/// The looks buffer's bytes: every row's words, little-endian (the GPU's order).
#[must_use]
pub fn looks_bytes(rows: &[LookRow]) -> Vec<u8> {
    rows.iter()
        .flat_map(|row| row.iter().flat_map(|word| word.to_le_bytes()))
        .collect()
}

/// The shape's layers as a texture array of RGBA8 integers.
#[must_use]
pub fn layers_image(data: &SkinData) -> Image {
    let (width, height) = data.layout;
    let layers = data.layer_ids.len().max(1);
    let mut bytes = data.array.clone();
    bytes.resize(usize::from(width) * usize::from(height) * 4 * layers, 0);
    let mut image = Image::new(
        Extent3d {
            width: u32::from(width),
            height: u32::from(height),
            depth_or_array_layers: u32::try_from(layers).unwrap_or(u32::MAX),
        },
        TextureDimension::D2,
        bytes,
        TextureFormat::Rgba8Uint,
        RenderAssetUsages::RENDER_WORLD,
    );
    // Explicit: with a single layer the default view would be a plain 2D texture.
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..Default::default()
    });
    image
}

/// The ramp table: one ramp per row, sRGB.
#[must_use]
pub fn ramps_image(data: &SkinData) -> Image {
    let rows = data.ramps.len().max(1);
    let mut bytes: Vec<u8> = data
        .ramps
        .iter()
        .flat_map(|ramp| ramp.iter().flat_map(|&[r, g, b]| [r, g, b, 255]))
        .collect();
    bytes.resize(RAMP_LEN * 4 * rows, 0);
    Image::new(
        Extent3d {
            width: RAMP_LEN as u32,
            height: u32::try_from(rows).unwrap_or(u32::MAX),
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        bytes,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    )
}

pub(super) fn plugin(app: &mut App) {
    embedded_asset!(app, "skin.wesl");
    embedded_asset!(app, "skin_prepass.wesl");
    app.add_plugins(MaterialPlugin::<SkinMaterial>::default());
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = include_str!("skin.wesl");

    /// The shader mirrors `SkinData::texel` (proven equal to the reference in `skin::tests`):
    /// the row layout, the walk from the top layer, the cut-out, the fixed rows and the shade
    /// rounding; and it lights through the shared function with its mesh tag's light.
    #[test]
    fn the_shader_reads_the_data_as_skin_data_does() {
        use super::super::skin::{LAYERS_AT, LOOK_WORDS, ROWS_AT};
        let parts: Vec<String> = vec![
            format!("const LOOK_WORDS: u32 = {LOOK_WORDS}u;"),
            format!("const LAYERS_AT: u32 = {LAYERS_AT}u;"),
            format!("const ROWS_AT: u32 = {ROWS_AT}u;"),
            format!("const RAMP_LAST: u32 = {}u;", RAMP_LEN - 1),
            format!(
                "const MAX_SKIN_LAYERS: u32 = {}u;",
                game_content::MAX_SKIN_LAYERS
            ),
            "(texel.r * RAMP_LAST + 127u) / 255u".into(),
            "skin_info.fixed_base + code - skin_info.channels".into(),
            "looks[base + ROWS_AT + code]".into(),
            "if texel.a == 0u".into(),
            "skin_texel(in.uv, tag >> 16u)".into(),
            "toon_shade_lit(pbr_input, NO_OCCLUSION, light, toon_look, held_light)".into(),
            "main_pass_post_lighting_processing(pbr_input, out.color)".into(),
            "@binding(112)".into(),
            "@binding(113)".into(),
            "@binding(114)".into(),
            "@binding(115)".into(),
        ];
        for part in &parts {
            assert!(SOURCE.contains(part.as_str()), "skin.wesl lost `{part}`");
        }
        assert_eq!(
            SHADER.strip_prefix("embedded://game_client/"),
            Some("character/skin.wesl")
        );
    }

    /// The prepass discards exactly where the main pass does: every layer of the look walked,
    /// a texel kept as soon as one covers it, the same row layout; and its normal keeps alpha 1
    /// so players stay outlined.
    #[test]
    fn the_prepass_masks_by_the_looks_coverage() {
        use super::super::skin::{LAYERS_AT, LOOK_WORDS};
        const PREPASS: &str = include_str!("skin_prepass.wesl");
        let parts: Vec<String> = vec![
            format!("const LOOK_WORDS: u32 = {LOOK_WORDS}u;"),
            format!("const LAYERS_AT: u32 = {LAYERS_AT}u;"),
            format!(
                "const MAX_SKIN_LAYERS: u32 = {}u;",
                game_content::MAX_SKIN_LAYERS
            ),
            "textureLoad(skin_layers, at, looks[base + LAYERS_AT + slot], 0).a != 0u".into(),
            "covered(in.uv, get_tag(in.instance_index) >> 16u)".into(),
            "@if(MAY_DISCARD)\n    discard_holes(in);".into(),
            "out.normal = vec4(normalize(in.world_normal) * 0.5 + vec3(0.5), 1.0);".into(),
            "@binding(112)".into(),
            "@binding(114)".into(),
            "@binding(115)".into(),
        ];
        let source = PREPASS.replace("\r\n", "\n");
        for part in &parts {
            assert!(
                source.contains(part.as_str()),
                "skin_prepass.wesl lost `{part}`"
            );
        }
        // The main pass and the prepass read the shape's numbers through one struct.
        let info = |text: &str| {
            let start = text.find("struct SkinInfo").unwrap();
            text[start..start + text[start..].find('}').unwrap()].to_owned()
        };
        assert_eq!(info(&source), info(&SOURCE.replace("\r\n", "\n")));
        assert_eq!(
            PREPASS_SHADER.strip_prefix("embedded://game_client/"),
            Some("character/skin_prepass.wesl")
        );
        assert!(matches!(
            SkinExtension::prepass_fragment_shader(),
            ShaderRef::Path(_)
        ));
        assert!(matches!(
            SkinExtension::prepass_vertex_shader(),
            ShaderRef::Default
        ));
    }

    /// `SkinInfo` in both shaders has the Rust struct's fields, in order and with matching
    /// types, and none is a WGSL reserved word: a reserved word only fails when the game
    /// builds the pipeline (`layout` did, found on the real game in step CH3d).
    #[test]
    fn the_skin_info_struct_matches_and_uses_no_reserved_word() {
        use crate::toon::shader_struct_fields;
        // WGSL's reserved words (W3C WGSL, "Reserved Words").
        const RESERVED: &[&str] = &[
            "NULL",
            "Self",
            "abstract",
            "active",
            "alignas",
            "alignof",
            "as",
            "asm",
            "asm_fragment",
            "async",
            "attribute",
            "auto",
            "await",
            "become",
            "cast",
            "catch",
            "class",
            "co_await",
            "co_return",
            "co_yield",
            "coherent",
            "column_major",
            "common",
            "compile",
            "compile_fragment",
            "concept",
            "const_cast",
            "consteval",
            "constexpr",
            "constinit",
            "crate",
            "debugger",
            "decltype",
            "delete",
            "demote",
            "demote_to_helper",
            "do",
            "dynamic_cast",
            "enum",
            "explicit",
            "export",
            "extends",
            "extern",
            "external",
            "fallthrough",
            "filter",
            "final",
            "finally",
            "friend",
            "from",
            "fxgroup",
            "get",
            "goto",
            "groupshared",
            "highp",
            "impl",
            "implements",
            "import",
            "inline",
            "instanceof",
            "interface",
            "layout",
            "lowp",
            "macro",
            "macro_rules",
            "match",
            "mediump",
            "meta",
            "mod",
            "module",
            "move",
            "mut",
            "mutable",
            "namespace",
            "new",
            "nil",
            "noexcept",
            "noinline",
            "nointerpolation",
            "non_coherent",
            "noncoherent",
            "noperspective",
            "null",
            "nullptr",
            "of",
            "operator",
            "package",
            "packoffset",
            "partition",
            "pass",
            "patch",
            "pixelfragment",
            "precise",
            "precision",
            "premerge",
            "priv",
            "protected",
            "pub",
            "public",
            "readonly",
            "ref",
            "regardless",
            "register",
            "reinterpret_cast",
            "require",
            "resource",
            "restrict",
            "self",
            "set",
            "shared",
            "sizeof",
            "smooth",
            "snorm",
            "static",
            "static_assert",
            "static_cast",
            "std",
            "subroutine",
            "super",
            "target",
            "template",
            "this",
            "thread_local",
            "throw",
            "trait",
            "try",
            "type",
            "typedef",
            "typeid",
            "typename",
            "typeof",
            "union",
            "unless",
            "unorm",
            "unsafe",
            "unsized",
            "use",
            "using",
            "varying",
            "virtual",
            "volatile",
            "wgsl",
            "where",
            "with",
            "writeonly",
            "yield",
        ];
        let expected = [
            "layout_size: vec2<u32>,",
            "channels: u32,",
            "fixed_base: u32,",
        ];
        let info = SkinInfo {
            layout_size: UVec2::ZERO,
            channels: 0,
            fixed_base: 0,
        };
        let SkinInfo {
            layout_size: _,
            channels: _,
            fixed_base: _,
        } = info; // the Rust struct has exactly these fields
        for (name, source) in [
            ("skin.wesl", SOURCE),
            ("skin_prepass.wesl", include_str!("skin_prepass.wesl")),
        ] {
            let source = source.replace("\r\n", "\n");
            let fields = shader_struct_fields(&source, "SkinInfo");
            assert_eq!(fields, expected, "{name}");
            for field in fields {
                let word = field.split(':').next().unwrap_or_default().trim();
                assert!(
                    !RESERVED.contains(&word),
                    "{name}: `{word}` is a WGSL reserved word"
                );
            }
        }
    }

    /// The images hold exactly the data's texels, as arrays even with one layer.
    #[test]
    fn the_images_hold_the_skin_data() {
        let skins = crate::content::load_player_skins(
            &crate::content::default_content_dir(),
            "mossholm_survival",
            "player",
        )
        .unwrap();
        let data = SkinData::build(&skins.def, "slim", &skins.images).unwrap();
        let layers = layers_image(&data);
        assert_eq!(layers.data.as_deref(), Some(data.array.as_slice()));
        assert_eq!(
            layers.texture_descriptor.size.depth_or_array_layers as usize,
            data.layer_ids.len()
        );
        assert_eq!(layers.texture_descriptor.format, TextureFormat::Rgba8Uint);
        assert_eq!(
            layers
                .texture_view_descriptor
                .as_ref()
                .and_then(|v| v.dimension),
            Some(TextureViewDimension::D2Array)
        );
        let ramps = ramps_image(&data);
        assert_eq!(ramps.texture_descriptor.size.width as usize, RAMP_LEN);
        assert_eq!(
            ramps.texture_descriptor.size.height as usize,
            data.ramps.len()
        );
        let row = data.look_row(&skins.def, &skins.def.defaults).unwrap();
        let bytes = looks_bytes(&[row]);
        assert_eq!(bytes.len(), 4 * super::super::skin::LOOK_WORDS);
        assert_eq!(bytes[0..4], row[0].to_le_bytes());
    }
}
