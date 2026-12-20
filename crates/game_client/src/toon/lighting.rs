//! The toon lighting shared by the terrain and the characters: `lighting.wesl`, a WESL module
//! every material shader imports (`import game_client::toon::lighting::{ToonLook, toon_shade};`),
//! so the ground's bands run through the characters unchanged. Its values are the [`ToonLook`]
//! uniform, built from [`ToonSettings`] and bound at [`TOON_LOOK_BINDING`] in every material
//! (`TerrainExtension::toon`, `CharacterExtension::toon`), written by
//! [`sync_materials`] when the settings change (no rebuild, no new material: the terrain
//! stays one batch).
//!
//! `toon_shade` applies the AO curve, then either Bevy's `apply_pbr_lighting` (the `Pbr`
//! preset) or the toon model: per directional light, N·L × shadow quantized into bands with
//! soft edges, shadow band = ambient × `shadow_tint` on a resaturated albedo, lit band =
//! ambient + sun × `light_tint`, plus a rim on the lit side; no specular. Fog and
//! tonemapping stay Bevy's (`main_pass_post_lighting_processing`, called by each shader).

use bevy::{
    asset::embedded_asset, prelude::*, render::render_resource::ShaderType, shader::Shader,
};

use super::{ToonSettings, finite_clamp};
use crate::character::material::{CharacterMaterial, CharacterMaterials};
use crate::terrain::chunks::{ChunkMaterial, CutoutMaterial};
use crate::terrain::material::TerrainMaterial;

/// `lighting.wesl`, embedded in the binary like the material shaders. Its import path is
/// `game_client::toon::lighting` (bevy_shader 0.20.1 `Shader::from_wesl`: the embedded path
/// without its extension, `/` turned into `::`).
pub const SHADER: &str = "embedded://game_client/toon/lighting.wesl";

/// Binding of [`ToonLook`] in every material whose shader calls `toon_shade` (the terrain's
/// and the characters', all checked by tests): clear of the bindings each
/// extension numbers from 100. The `#[uniform(110)]` attributes cannot name it: tests check the shaders against it.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "attributes take a literal; tests read it")
)]
pub const TOON_LOOK_BINDING: u32 = 110;

/// Most light bands. Not a tunable: a sanity bound (past it the bands are a smooth ramp).
pub const MAX_BANDS: u32 = 8;

/// Narrowest span between the shadow and the light thresholds: the shader divides by it.
pub const MIN_BAND_SPAN: f32 = 0.01;

/// Largest tint component: tints are multipliers (brightness included), not colours.
pub const MAX_TINT: f32 = 4.0;

/// The scene's light levels, which every preset shades with (INV-22): `Default` is the code
/// default, the `lighting` section of the client's `client.ron` (`crate::settings`) overrides
/// it. Read once, when the windowed app is built (the ambient light) and when the sun is
/// spawned (`crate::build_app`).
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct LightingSettings {
    /// Brightness of the ambient light that fills every shadow (Bevy's `GlobalAmbientLight`).
    pub ambient_brightness: f32,
    /// Illuminance of the sun (the directional light), in lux.
    pub sun_illuminance: f32,
}

impl Default for LightingSettings {
    fn default() -> Self {
        Self {
            ambient_brightness: 600.0,
            sun_illuminance: 8_000.0,
        }
    }
}

/// The values of `toon_shade`, `ToonLook` in `lighting.wesl` (same fields, same order:
/// checked by a test), every one in range (no NaN, no division by zero). Tints are linear
/// RGB, alpha unused.
#[derive(ShaderType, Reflect, Clone, Copy, Debug, PartialEq)]
pub struct ToonLook {
    pub shadow_tint: Vec4,
    pub light_tint: Vec4,
    /// [`super::ToonLighting::shader_mode`].
    pub mode: u32,
    /// 2 to [`MAX_BANDS`], as a float.
    pub bands: f32,
    pub band_softness: f32,
    pub shadow_threshold: f32,
    /// At least [`MIN_BAND_SPAN`] above `shadow_threshold`.
    pub light_threshold: f32,
    pub shadow_saturation: f32,
    pub rim_strength: f32,
    pub rim_width: f32,
    pub ao_min: f32,
    pub ao_exponent: f32,
    /// [`ToonSettings::block_light`].
    pub block_light: f32,
    /// [`ToonSettings::darkness`].
    pub darkness: f32,
}

impl ToonLook {
    pub fn new(settings: &ToonSettings) -> Self {
        let shadow_threshold = finite_clamp(settings.shadow_threshold, 0.0, 1.0 - MIN_BAND_SPAN);
        Self {
            shadow_tint: tint(settings.shadow_tint),
            light_tint: tint(settings.light_tint),
            mode: settings.lighting.shader_mode(),
            bands: settings.bands.clamp(2, MAX_BANDS) as f32,
            band_softness: finite_clamp(settings.band_softness, 0.01, 1.0),
            shadow_threshold,
            // The upper bound never below the lower one (rounding near 1).
            light_threshold: finite_clamp(
                settings.light_threshold,
                shadow_threshold + MIN_BAND_SPAN,
                (shadow_threshold + MIN_BAND_SPAN).max(1.0),
            ),
            shadow_saturation: finite_clamp(settings.shadow_saturation, 0.0, 4.0),
            rim_strength: finite_clamp(settings.rim_strength, 0.0, 4.0),
            rim_width: finite_clamp(settings.rim_width, 0.01, 1.0),
            ao_min: finite_clamp(settings.ao_min, 0.0, 1.0),
            ao_exponent: finite_clamp(settings.ao_exponent, 0.1, 4.0),
            block_light: finite_clamp(settings.block_light, 0.0, 4.0),
            darkness: finite_clamp(settings.darkness, 0.0, 1.0),
        }
    }
}

impl Default for ToonLook {
    /// The default settings' look, until [`sync_materials`] writes the current one.
    fn default() -> Self {
        Self::new(&ToonSettings::default())
    }
}

/// A colour as a linear RGB multiplier in `0..=MAX_TINT`, alpha 1.
fn tint(color: Color) -> Vec4 {
    let linear = LinearRgba::from(color);
    let channel = |value: f32| finite_clamp(value, 0.0, MAX_TINT);
    Vec4::new(
        channel(linear.red),
        channel(linear.green),
        channel(linear.blue),
        1.0,
    )
}

/// Keeps `lighting.wesl` loaded: it is only ever imported, never a pipeline's own shader, so
/// nothing else holds a handle to it (Bevy's `load_shader_library!` forgets the handle
/// instead, which the workspace's `mem_forget` lint refuses).
#[derive(Resource, Debug)]
struct ToonShaderLibrary(
    #[expect(dead_code, reason = "held only to keep the shader library loaded")] Handle<Shader>,
);

pub fn plugin(app: &mut App) {
    embedded_asset!(app, "lighting.wesl");
    let library = app.world().resource::<AssetServer>().load(SHADER);
    app.insert_resource(ToonShaderLibrary(library))
        .add_systems(Update, sync_materials);
}

/// Writes the current [`ToonLook`] into the terrain and character materials when it
/// differs (compared through `Deref` first: a write through `DerefMut` marks the material
/// changed and re-specializes its entities). Materials not created yet are skipped; the
/// character materials are the few of [`CharacterMaterials`] (one per source material).
pub fn sync_materials(
    settings: Res<'_, ToonSettings>,
    (terrain, cutout): (
        Option<Res<'_, ChunkMaterial>>,
        Option<Res<'_, CutoutMaterial>>,
    ),
    characters: Option<Res<'_, CharacterMaterials>>,
    terrain_materials: Option<ResMut<'_, Assets<TerrainMaterial>>>,
    character_materials: Option<ResMut<'_, Assets<CharacterMaterial>>>,
) {
    let look = ToonLook::new(&settings);
    if let Some(mut materials) = terrain_materials {
        // The opaque and the cutout terrain (ADR 0022 stage D).
        let handles = [
            terrain.as_ref().map(|material| &material.0),
            cutout.as_ref().map(|material| &material.0),
        ];
        for handle in handles.into_iter().flatten() {
            if materials
                .get(handle)
                .is_some_and(|material| material.extension.toon != look)
                && let Some(mut material) = materials.get_mut(handle)
            {
                material.extension.toon = look;
            }
        }
    }
    if let (Some(characters), Some(mut materials)) = (characters, character_materials) {
        for handle in characters.materials() {
            if materials
                .get(handle)
                .is_some_and(|material| material.extension.toon != look)
                && let Some(mut material) = materials.get_mut(handle)
            {
                material.extension.toon = look;
            }
        }
    }
}

/// Shader errors only show at runtime: these tests check what the shaders share with Rust as
/// text, like the terrain material's tests.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::toon::{ToonLighting, ToonPreset, shader_struct_fields};

    const SOURCE: &str = include_str!("lighting.wesl");
    const TERRAIN: &str = include_str!("../terrain/terrain.wesl");
    const CHARACTER: &str = include_str!("../character/character.wesl");

    /// `ToonLook` in the shader has the Rust struct's fields, in the same order and with the
    /// same types (`Vec4` is `vec4<f32>`), so the uniform layouts agree.
    #[test]
    fn shader_struct_matches_the_rust_one() {
        assert_eq!(
            shader_struct_fields(SOURCE, "ToonLook"),
            [
                "shadow_tint: vec4<f32>,",
                "light_tint: vec4<f32>,",
                "mode: u32,",
                "bands: f32,",
                "band_softness: f32,",
                "shadow_threshold: f32,",
                "light_threshold: f32,",
                "shadow_saturation: f32,",
                "rim_strength: f32,",
                "rim_width: f32,",
                "ao_min: f32,",
                "ao_exponent: f32,",
                "block_light: f32,",
                "darkness: f32,",
            ]
        );
        // Two vec4 (32 bytes) and twelve 4-byte scalars, rounded up to 16 bytes.
        assert_eq!(ToonLook::min_size().get(), 80);
    }

    #[test]
    fn shader_modes_match_the_rust_ones() {
        for (name, lighting) in [
            ("MODE_PBR", ToonLighting::Pbr),
            ("MODE_TOON", ToonLighting::Toon),
        ] {
            let line = format!("const {name}: u32 = {}u;", lighting.shader_mode());
            assert!(
                SOURCE.contains(&line),
                "lighting.wesl must declare `{line}`"
            );
        }
    }

    /// Every material shader imports the module, binds the uniform at [`TOON_LOOK_BINDING`]
    /// and the held light at `HELD_LIGHT_BINDING`, and lights through `toon_shade_lit` (the
    /// voxel light and the held light on `toon_shade`, ADR 0042; the characters' light from
    /// their `MeshTag`), never Bevy's `apply_pbr_lighting` directly.
    #[test]
    fn every_material_lights_through_the_shared_function() {
        let binding = format!("@binding({TOON_LOOK_BINDING})\nvar<uniform> toon_look: ToonLook;");
        let held = format!(
            "@binding({})\nvar<storage, read> held_light: HeldLight;",
            crate::toon::held_light::HELD_LIGHT_BINDING
        );
        for (name, source) in [("terrain.wesl", TERRAIN), ("character.wesl", CHARACTER)] {
            let source = source.replace("\r\n", "\n");
            let import =
                "import game_client::toon::lighting::{HeldLight, ToonLook, toon_shade_lit};";
            let call = "toon_look, held_light);";
            for part in [
                import,
                binding.as_str(),
                held.as_str(),
                "toon_shade_lit(pbr_input, ",
                call,
            ] {
                assert!(source.contains(part), "{name} must contain `{part}`");
            }
            assert!(
                !source.contains("apply_pbr_lighting("),
                "{name} must light through `toon_shade`"
            );
        }
        // The import path is the embedded path (bevy_shader 0.20.1 `Shader::from_wesl`).
        assert_eq!(
            SHADER
                .strip_prefix("embedded://")
                .and_then(|path| path.strip_suffix(".wesl"))
                .map(|path| path.replace('/', "::")),
            Some("game_client::toon::lighting".to_owned())
        );
    }

    #[test]
    fn the_look_is_always_safe() {
        let bad = ToonSettings {
            bands: 0,
            band_softness: f32::NAN,
            shadow_threshold: 2.0,
            light_threshold: f32::NAN,
            shadow_tint: Color::linear_rgb(f32::NAN, -1.0, 99.0),
            shadow_saturation: f32::INFINITY,
            rim_strength: -1.0,
            rim_width: 0.0,
            ao_min: f32::NAN,
            ao_exponent: 0.0,
            ..ToonSettings::default()
        };
        let look = ToonLook::new(&bad);
        assert_eq!(look.bands, 2.0);
        assert_eq!(look.band_softness, 0.01);
        assert_eq!(look.shadow_threshold, 1.0 - MIN_BAND_SPAN);
        assert!(look.light_threshold - look.shadow_threshold >= MIN_BAND_SPAN - 1e-6);
        assert!(look.light_threshold <= 1.0 + 1e-6);
        assert_eq!(look.shadow_tint, Vec4::new(0.0, 0.0, MAX_TINT, 1.0));
        assert_eq!(look.shadow_saturation, 4.0);
        assert_eq!(look.rim_strength, 0.0);
        assert_eq!(look.rim_width, 0.01);
        assert_eq!(look.ao_min, 0.0);
        assert_eq!(look.ao_exponent, 0.1);

        let many = ToonLook::new(&ToonSettings {
            bands: 1_000,
            light_threshold: 0.0,
            ..ToonSettings::default()
        });
        assert_eq!(many.bands, MAX_BANDS as f32);
        assert_eq!(
            many.light_threshold,
            many.shadow_threshold + MIN_BAND_SPAN,
            "a light threshold under the shadow one is raised above it"
        );
    }

    /// The `Pbr` preset reproduces the look before P7: Bevy's lighting and the AO factor
    /// `0.55 + 0.45 × level` the terrain shader used.
    #[test]
    fn the_pbr_preset_keeps_the_old_look() {
        let look = ToonLook::new(&ToonPreset::Pbr.settings());
        assert_eq!(look.mode, ToonLighting::Pbr.shader_mode());
        assert_eq!((look.ao_min, look.ao_exponent), (0.55, 1.0));
    }

    /// The material is written only when the look changes, then left alone.
    #[test]
    fn sync_writes_the_terrain_material_when_the_settings_change() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<Assets<TerrainMaterial>>()
            .init_resource::<ToonSettings>()
            .add_systems(Update, sync_materials);
        let handle = app
            .world_mut()
            .resource_mut::<Assets<TerrainMaterial>>()
            .add(TerrainMaterial {
                base: StandardMaterial::default(),
                extension: crate::terrain::material::TerrainExtension {
                    textures: Handle::default(),
                    toon: ToonLook::new(&ToonPreset::Pbr.settings()),
                    held_light: Handle::default(),
                },
            });
        app.insert_resource(ChunkMaterial(handle.clone()));
        app.update();
        let toon = |app: &App| {
            app.world()
                .resource::<Assets<TerrainMaterial>>()
                .get(&handle)
                .unwrap()
                .extension
                .toon
        };
        assert_eq!(toon(&app), ToonLook::new(&ToonSettings::default()));

        app.world_mut()
            .resource_mut::<ToonSettings>()
            .switch_to(ToonPreset::CelHard);
        app.update();
        assert_eq!(toon(&app), ToonLook::new(&ToonPreset::CelHard.settings()));
    }
}
