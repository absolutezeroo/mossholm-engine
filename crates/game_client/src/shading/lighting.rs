//! The shading shared by the terrain and the characters (ADR 0044): `lighting.wesl`, a WESL
//! module every lit material shader imports
//! (`import game_client::shading::lighting::{HeldLight, ShadingLook, shade_lit};`), so the
//! ground and the characters are lit alike. Its values are the [`ShadingLook`] uniform, built
//! from [`ShadingSettings`] and bound at [`SHADING_LOOK_BINDING`] in every material
//! (`TerrainExtension::shading`, `CharacterExtension::shading`, `SkinExtension::shading`),
//! written by [`sync_materials`] when the settings change (no rebuild, no new material: the
//! terrain stays one batch).
//!
//! `shade_lit`: the albedo times a fixed brightness per face, the corner's AO and the voxel
//! light (ADR 0042). Fog stays Bevy's (`main_pass_post_lighting_processing`, called by each
//! shader); the camera has no tonemapping.

use bevy::{
    asset::embedded_asset, prelude::*, render::render_resource::ShaderType, shader::Shader,
};

use super::{ShadingSettings, finite_clamp};
use crate::character::material::{CharacterMaterial, CharacterMaterials};
use crate::character::skin_material::{SkinLooks, SkinMaterial};
use crate::terrain::chunks::{ChunkMaterial, CutoutMaterial, TranslucentMaterial};
use crate::terrain::far::FarMaterial;
use crate::terrain::material::TerrainMaterial;

/// `lighting.wesl`, embedded in the binary like the material shaders. Its import path is
/// `game_client::shading::lighting` (bevy_shader 0.20.1 `Shader::from_wesl`: the embedded
/// path without its extension, `/` turned into `::`).
pub const SHADER: &str = "embedded://game_client/shading/lighting.wesl";

/// Binding of [`ShadingLook`] in every material whose shader calls `shade_lit` (the
/// terrain's and the characters', all checked by tests): clear of the bindings each extension
/// numbers from 100. The `#[uniform(110)]` attributes cannot name it: tests check the shaders
/// against it.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "attributes take a literal; tests read it")
)]
pub const SHADING_LOOK_BINDING: u32 = 110;

/// Largest face brightness and block light factor: multipliers, a sanity bound.
pub const MAX_FACTOR: f32 = 4.0;

/// The values of `shade_lit`, `ShadingLook` in `lighting.wesl` (same fields, same order:
/// checked by a test), every one in range (no NaN).
#[derive(ShaderType, Reflect, Clone, Copy, Debug, PartialEq)]
pub struct ShadingLook {
    pub top: f32,
    pub north_south: f32,
    pub east_west: f32,
    pub bottom: f32,
    pub ao_min: f32,
    pub ao_exponent: f32,
    /// [`ShadingSettings::block_light`].
    pub block_light: f32,
    /// [`ShadingSettings::darkness`].
    pub darkness: f32,
    /// [`ShadingSettings::far_bottom`].
    pub far_bottom: f32,
}

impl ShadingLook {
    pub fn new(settings: &ShadingSettings) -> Self {
        let face = |value: f32| finite_clamp(value, 0.0, MAX_FACTOR);
        Self {
            top: face(settings.top),
            north_south: face(settings.north_south),
            east_west: face(settings.east_west),
            bottom: face(settings.bottom),
            ao_min: finite_clamp(settings.ao_min, 0.0, 1.0),
            ao_exponent: finite_clamp(settings.ao_exponent, 0.1, 4.0),
            block_light: finite_clamp(settings.block_light, 0.0, MAX_FACTOR),
            darkness: finite_clamp(settings.darkness, 0.0, 1.0),
            far_bottom: finite_clamp(settings.far_bottom, 0.0, 1.0),
        }
    }
}

impl Default for ShadingLook {
    /// The default settings' look, until [`sync_materials`] writes the current one.
    fn default() -> Self {
        Self::new(&ShadingSettings::default())
    }
}

/// Keeps `lighting.wesl` loaded: it is only ever imported, never a pipeline's own shader, so
/// nothing else holds a handle to it (Bevy's `load_shader_library!` forgets the handle
/// instead, which the workspace's `mem_forget` lint refuses).
#[derive(Resource, Debug)]
struct ShadingShaderLibrary(
    #[expect(dead_code, reason = "held only to keep the shader library loaded")] Handle<Shader>,
);

pub fn plugin(app: &mut App) {
    embedded_asset!(app, "lighting.wesl");
    let library = app.world().resource::<AssetServer>().load(SHADER);
    app.insert_resource(ShadingShaderLibrary(library))
        .add_systems(
            Update,
            sync_materials
                .in_set(crate::schedule::ClientSet::Scene)
                .after(crate::character::looks::write_looks),
        );
}

/// Writes the current [`ShadingLook`] into the terrain and character materials when it
/// differs (compared through `Deref` first: a write through `DerefMut` marks the material
/// changed and re-specializes its entities). Materials not created yet are skipped; the
/// character materials are the few of [`CharacterMaterials`] (one per source material).
pub fn sync_materials(
    settings: Res<'_, ShadingSettings>,
    (terrain, cutout, translucent, far): (
        Option<Res<'_, ChunkMaterial>>,
        Option<Res<'_, CutoutMaterial>>,
        Option<Res<'_, TranslucentMaterial>>,
        Option<Res<'_, FarMaterial>>,
    ),
    characters: Option<Res<'_, CharacterMaterials>>,
    terrain_materials: Option<ResMut<'_, Assets<TerrainMaterial>>>,
    character_materials: Option<ResMut<'_, Assets<CharacterMaterial>>>,
    (skin, skin_materials): (
        Option<Res<'_, SkinLooks>>,
        Option<ResMut<'_, Assets<SkinMaterial>>>,
    ),
) {
    let look = ShadingLook::new(&settings);
    if let Some(mut materials) = terrain_materials {
        // The opaque and the cutout terrain (ADR 0022 stage D), the translucent fluids (ADR
        // 0047) and the far view's (ADR 0046).
        let handles = [
            terrain.as_ref().map(|material| &material.0),
            cutout.as_ref().map(|material| &material.0),
            translucent.as_ref().map(|material| &material.0),
            far.as_ref().map(|material| &material.0),
        ];
        for handle in handles.into_iter().flatten() {
            if materials
                .get(handle)
                .is_some_and(|material| material.extension.shading != look)
                && let Some(mut material) = materials.get_mut(handle)
            {
                material.extension.shading = look;
            }
        }
    }
    if let (Some(characters), Some(mut materials)) = (characters, character_materials) {
        for handle in characters.materials() {
            if materials
                .get(handle)
                .is_some_and(|material| material.extension.shading != look)
                && let Some(mut material) = materials.get_mut(handle)
            {
                material.extension.shading = look;
            }
        }
    }
    // The players' skin materials, one per body shape (ADR 0043).
    if let (Some(skin), Some(mut materials)) = (skin, skin_materials) {
        for handle in &skin.materials {
            if materials
                .get(handle)
                .is_some_and(|material| material.extension.shading != look)
                && let Some(mut material) = materials.get_mut(handle)
            {
                material.extension.shading = look;
            }
        }
    }
}

/// Shader errors only show at runtime: these tests check what the shaders share with Rust as
/// text, like the terrain material's tests.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::shading::shader_struct_fields;

    const SOURCE: &str = include_str!("lighting.wesl");
    const TERRAIN: &str = include_str!("../terrain/terrain.wesl");
    const CHARACTER: &str = include_str!("../character/character.wesl");
    const SKIN: &str = include_str!("../character/skin.wesl");

    /// `ShadingLook` in the shader has the Rust struct's fields, in the same order and with
    /// the same types, so the uniform layouts agree.
    #[test]
    fn shader_struct_matches_the_rust_one() {
        assert_eq!(
            shader_struct_fields(SOURCE, "ShadingLook"),
            [
                "top: f32,",
                "north_south: f32,",
                "east_west: f32,",
                "bottom: f32,",
                "ao_min: f32,",
                "ao_exponent: f32,",
                "block_light: f32,",
                "darkness: f32,",
                "far_bottom: f32,",
            ]
        );
        assert_eq!(ShadingLook::min_size().get(), 36);
    }

    /// Every lit material shader imports the module, binds the uniform at
    /// [`SHADING_LOOK_BINDING`] and the held light at `HELD_LIGHT_BINDING`, and lights through
    /// `shade_lit`, never Bevy's `apply_pbr_lighting` nor a cast shadow.
    #[test]
    fn every_material_lights_through_the_shared_function() {
        let binding =
            format!("@binding({SHADING_LOOK_BINDING})\nvar<uniform> shading_look: ShadingLook;");
        let held = format!(
            "@binding({})\nvar<storage, read> held_light: HeldLight;",
            crate::shading::held_light::HELD_LIGHT_BINDING
        );
        for (name, source) in [
            ("terrain.wesl", TERRAIN),
            ("character.wesl", CHARACTER),
            ("skin.wesl", SKIN),
        ] {
            let source = source.replace("\r\n", "\n");
            let import =
                "import game_client::shading::lighting::{HeldLight, ShadingLook, shade_lit};";
            for part in [
                import,
                binding.as_str(),
                held.as_str(),
                "shade_lit(pbr_input, ",
                "shading_look, held_light);",
            ] {
                assert!(source.contains(part), "{name} must contain `{part}`");
            }
            for forbidden in ["apply_pbr_lighting(", "fetch_directional_shadow("] {
                assert!(
                    !source.contains(forbidden),
                    "{name} must not call `{forbidden}`"
                );
            }
        }
        assert!(!SOURCE.contains("fetch_directional_shadow("));
        // The import path is the embedded path (bevy_shader 0.20.1 `Shader::from_wesl`).
        assert_eq!(
            SHADER
                .strip_prefix("embedded://")
                .and_then(|path| path.strip_suffix(".wesl"))
                .map(|path| path.replace('/', "::")),
            Some("game_client::shading::lighting".to_owned())
        );
    }

    /// The shader weights the face brightnesses by the normal's squared components: a voxel
    /// face takes exactly its own value (the line the test reads is the shader's).
    #[test]
    fn faces_take_their_own_brightness() {
        for line in [
            "let vertical = select(look.bottom, look.top, n.y > 0.0);",
            "return w.x * look.east_west + w.y * vertical + w.z * look.north_south;",
        ] {
            assert!(SOURCE.contains(line), "lighting.wesl lost `{line}`");
        }
        // The same rule on the CPU, for the six faces and a slanted normal.
        let look = ShadingLook::default();
        let face = |n: Vec3| {
            let n = n.normalize();
            let w = n * n;
            let vertical = if n.y > 0.0 { look.top } else { look.bottom };
            w.x * look.east_west + w.y * vertical + w.z * look.north_south
        };
        assert_eq!(face(Vec3::Y), 1.0);
        assert_eq!(face(Vec3::NEG_Y), 0.5);
        assert_eq!(face(Vec3::Z), 0.8);
        assert_eq!(face(Vec3::NEG_Z), 0.8);
        assert_eq!(face(Vec3::X), 0.6);
        assert_eq!(face(Vec3::NEG_X), 0.6);
        let slanted = face(Vec3::new(1.0, 1.0, 0.0));
        assert!(
            (slanted - 0.8).abs() < 1e-6,
            "half top, half east: {slanted}"
        );
    }

    #[test]
    fn the_look_is_always_safe() {
        let bad = ShadingSettings {
            top: f32::NAN,
            north_south: -1.0,
            east_west: 99.0,
            ao_min: f32::NAN,
            ao_exponent: 0.0,
            block_light: f32::INFINITY,
            darkness: 2.0,
            far_bottom: f32::NAN,
            ..ShadingSettings::default()
        };
        let look = ShadingLook::new(&bad);
        assert_eq!(look.top, 0.0);
        assert_eq!(look.north_south, 0.0);
        assert_eq!(look.east_west, MAX_FACTOR);
        assert_eq!(look.ao_min, 0.0);
        assert_eq!(look.ao_exponent, 0.1);
        assert_eq!(look.block_light, MAX_FACTOR);
        assert_eq!(look.darkness, 1.0);
        assert_eq!(look.far_bottom, 0.0);
    }

    /// The material is written only when the look changes, then left alone.
    #[test]
    fn sync_writes_the_terrain_material_when_the_settings_change() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<Assets<TerrainMaterial>>()
            .init_resource::<ShadingSettings>()
            .add_systems(Update, sync_materials);
        let handle = app
            .world_mut()
            .resource_mut::<Assets<TerrainMaterial>>()
            .add(TerrainMaterial {
                base: StandardMaterial::default(),
                extension: crate::terrain::material::TerrainExtension {
                    textures: Handle::default(),
                    shading: ShadingLook::new(&ShadingSettings {
                        top: 0.5,
                        ..ShadingSettings::default()
                    }),
                    held_light: Handle::default(),
                    tints: Handle::default(),
                    drawn_mask: Handle::default(),
                    frames: Handle::default(),
                    moving_boxes: Handle::default(),
                    moving_poses: Handle::default(),
                    model_corners: Handle::default(),
                    far: false,
                },
            });
        app.insert_resource(ChunkMaterial(handle.clone()));
        app.update();
        let shading = |app: &App| {
            app.world()
                .resource::<Assets<TerrainMaterial>>()
                .get(&handle)
                .unwrap()
                .extension
                .shading
        };
        assert_eq!(shading(&app), ShadingLook::default());

        app.world_mut().resource_mut::<ShadingSettings>().darkness = 0.2;
        app.update();
        assert_eq!(
            shading(&app),
            ShadingLook::new(&ShadingSettings {
                darkness: 0.2,
                ..ShadingSettings::default()
            })
        );
    }
}
