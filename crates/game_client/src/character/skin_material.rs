//! The players' material (ADR 0043 of `docs/specs/characters.md`): Bevy's
//! `StandardMaterial` as the glTF loader imports it from the body shape's model (normals,
//! alpha mask), extended with the skin data `character::skin` builds and lit by the embedded
//! `skin.wesl` through the shared `shade_lit` (ADR 0044: no prepass, no shadow pass).
//!
//! **One material per body shape, never per player**: a player's look is a row of the
//! [`SkinLooks`] storage buffer, named by the high 11 bits of its meshes' `MeshTag` (the low 16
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
use crate::shading::ShadingLook;
use game_content::skins::RAMP_LEN;

/// `skin.wesl`, embedded in the binary like the other shaders (engine code, not pack content).
const SHADER: &str = "embedded://game_client/character/skin.wesl";

pub type SkinMaterial = ExtendedMaterial<StandardMaterial, SkinExtension>;

/// What `skin.wesl` reads besides the glTF material: the shading (110) and frame light (111)
/// shared with every lit material, the shape's layers (112), the ramp table (113), the looks
/// (114) and the shape's numbers (115).
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct SkinExtension {
    /// Written by `shading::lighting::sync_materials` when the settings change.
    #[uniform(110)]
    pub shading: ShadingLook,
    /// What the whole frame shares (the held light, the sky's), as the other lit materials have it.
    #[storage(111, read_only)]
    pub frame_light: Handle<ShaderBuffer>,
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
    fn vertex_shader() -> ShaderRef {
        super::material::VERTEX.into()
    }

    fn fragment_shader() -> ShaderRef {
        SHADER.into()
    }

    /// No depth or normal prepass (ADR 0044: no outline, no effect reads them).
    fn enable_prepass() -> bool {
        false
    }

    /// No shadow pass (ADR 0044: the base game casts no shadow).
    fn enable_shadows() -> bool {
        false
    }
}

/// The players' materials, the looks buffer they share and what fills it.
#[derive(Resource, Debug)]
pub struct SkinLooks {
    /// One per body shape that can be drawn.
    pub materials: Vec<Handle<SkinMaterial>>,
    pub buffer: Handle<ShaderBuffer>,
    /// The data of each of those shapes, by its name: a look's row is computed from its own.
    pub bodies: std::collections::BTreeMap<String, super::skin::SkinData>,
    /// The rows written in the buffer; row 0 is the default look.
    pub table: super::looks::LookTable,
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
                "const MAX_DRAWN_LAYERS: u32 = {}u;",
                game_content::skins::MAX_DRAWN_LAYERS
            ),
            "(texel.r * RAMP_LAST + 127u) / 255u".into(),
            "skin_info.fixed_base + code - skin_info.channels".into(),
            "looks[base + ROWS_AT + code]".into(),
            "if texel.a == 0u".into(),
            "skin_texel(in.uv, tag >> 21u)".into(),
            "frame.tints[(tag >> 16u) & 31u]".into(),
            "shade_lit(pbr_input, NO_OCCLUSION, light, shading_look, frame_light)".into(),
            "with_fog(pbr_input, out.color, frame_light)".into(),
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

    /// The players have no prepass and no shadow pass (ADR 0044).
    #[test]
    fn players_have_no_prepass_nor_shadows() {
        assert!(!SkinExtension::enable_prepass());
        assert!(!SkinExtension::enable_shadows());
    }

    /// `SkinInfo` in the shader has the Rust struct's fields, in order and with matching
    /// types, and none is a WGSL reserved word: a reserved word only fails when the game
    /// builds the pipeline (`layout` did, found on the real game).
    #[test]
    fn the_skin_info_struct_matches_and_uses_no_reserved_word() {
        use crate::shading::shader_struct_fields;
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
        for (name, source) in [("skin.wesl", SOURCE)] {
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
