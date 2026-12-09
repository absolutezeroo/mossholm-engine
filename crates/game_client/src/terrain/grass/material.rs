//! The grass material: Bevy's `StandardMaterial` (lighting, shadows received, fog) extended
//! with the block texture array, whose sprite layer the cards sample, and the [`GrassLook`]
//! colour values. One instance shared by every grass mesh, so they batch together; separate
//! from the terrain material, whose batch stays as it was.
//!
//! Alpha cutout (`AlphaMode::Mask(0.5)`, the `AlphaMask3d` phase, right after the opaque
//! terrain in the same render pass), both faces drawn, casts no shadow (owner's decision;
//! thin alpha-tested shadows flicker and multiply the cost by the cascades, research note
//! §5.3). `grass.wesl` provides the vertex and fragment stages of both the main pass and the
//! prepass, so a depth prepass (planned with the toon outlines, P7) gets the cut-out cards,
//! not solid quads.

use std::sync::Arc;

use bevy::{
    asset::embedded_asset,
    pbr::{ExtendedMaterial, MaterialExtension},
    prelude::*,
    render::render_resource::{AsBindGroup, ShaderType},
    shader::ShaderRef,
};

use super::cards::{CoverLooks, Sprite};
use super::{GrassSettings, TEMPORARY_COVER};
use crate::terrain::chunks::{Appearances, BlockLooks};
use crate::terrain::material::{BlockTextureArray, create_material};
use crate::terrain::textures::{BlockTextures, TEXTURE_SIZE};

/// `grass.wesl`, embedded in the binary like `terrain.wesl` (engine code, not pack content).
const SHADER: &str = "embedded://game_client/terrain/grass/grass.wesl";

/// Smallest colour noise cell, in blocks: the shader divides by it.
const MIN_NOISE_SCALE: f32 = 0.5;

pub type GrassMaterial = ExtendedMaterial<StandardMaterial, GrassExtension>;

/// The extension's bindings start at 100, after `StandardMaterial`'s (as the terrain's).
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct GrassExtension {
    /// The block texture array (`BlockTextureArray`), shared with the terrain.
    #[texture(100, dimension = "2d_array")]
    #[sampler(101)]
    pub textures: Handle<Image>,
    #[uniform(102)]
    pub look: GrassLook,
}

/// Colour values of the cards, `GrassLook` in `grass.wesl` (same fields, same order: checked
/// by a test). From [`GrassSettings`]; a change updates the material, no rebuild.
#[derive(ShaderType, Clone, Copy, Debug, PartialEq)]
pub struct GrassLook {
    pub root_value: f32,
    pub tip_value: f32,
    pub tip_warmth: f32,
    pub noise_strength: f32,
    pub noise_scale: f32,
}

impl GrassLook {
    pub fn new(settings: &GrassSettings) -> Self {
        Self {
            root_value: settings.root_value,
            tip_value: settings.tip_value,
            tip_warmth: settings.tip_warmth,
            noise_strength: settings.noise_strength,
            // Not `max`, which keeps a NaN.
            noise_scale: if settings.noise_scale > MIN_NOISE_SCALE {
                settings.noise_scale
            } else {
                MIN_NOISE_SCALE
            },
        }
    }
}

impl MaterialExtension for GrassExtension {
    fn vertex_shader() -> ShaderRef {
        SHADER.into()
    }

    fn fragment_shader() -> ShaderRef {
        SHADER.into()
    }

    fn prepass_vertex_shader() -> ShaderRef {
        SHADER.into()
    }

    fn prepass_fragment_shader() -> ShaderRef {
        SHADER.into()
    }

    /// No shadow pipeline at all (grass entities also carry `NotShadowCaster`). Receiving
    /// shadows does not depend on it.
    fn enable_shadows() -> bool {
        false
    }
}

/// Which blocks grow grass and its sprite, shared with the build tasks. Absent when the
/// [`TEMPORARY_COVER`] rule finds no texture to use: then there is no grass.
#[derive(Resource, Clone, Debug)]
pub struct GrassLooks(pub Arc<CoverLooks>);

/// The material shared by every grass mesh.
#[derive(Resource, Clone, Debug)]
pub struct GrassMaterialHandle(pub Handle<GrassMaterial>);

pub fn plugin(app: &mut App) {
    embedded_asset!(app, "grass.wesl");
    app.add_plugins(MaterialPlugin::<GrassMaterial>::default())
        .add_systems(
            Startup,
            (
                // `create_material` removes `BlockTextures` and inserts `BlockTextureArray`.
                prepare_looks.before(create_material),
                create_grass_material.after(create_material),
            ),
        )
        .add_systems(
            Update,
            update_look.run_if(resource_changed::<GrassSettings>),
        );
}

fn prepare_looks(
    mut commands: Commands<'_, '_>,
    textures: Res<'_, BlockTextures>,
    appearances: Res<'_, Appearances>,
) {
    match cover_looks(&textures, &appearances.0) {
        Ok(looks) => {
            let sprite = looks.sprite();
            info!(
                "grass cards: sprite `{}` (layer {}, uv {:?} to {:?})",
                TEMPORARY_COVER.sprite, sprite.layer, sprite.uv_min, sprite.uv_max
            );
            commands.insert_resource(GrassLooks(Arc::new(looks)));
        }
        Err(reason) => warn!("no grass cards: {reason}"),
    }
}

/// The [`TEMPORARY_COVER`] rule resolved against the loaded textures.
fn cover_looks(textures: &BlockTextures, looks: &BlockLooks) -> Result<CoverLooks, String> {
    let rule = TEMPORARY_COVER;
    let top = textures
        .layer_of(rule.top_texture)
        .ok_or_else(|| format!("no block uses the `{}` texture", rule.top_texture))?;
    let layer = textures
        .layer_of(rule.sprite)
        .ok_or_else(|| format!("no `{}` sprite texture", rule.sprite))?;
    let sprite = textures
        .layer_rgba(layer)
        .and_then(|rgba| Sprite::from_rgba(layer, rgba, TEXTURE_SIZE))
        .ok_or_else(|| format!("the `{}` sprite is fully transparent", rule.sprite))?;
    Ok(CoverLooks::from_top_layer(looks, top, sprite))
}

fn create_grass_material(
    mut commands: Commands<'_, '_>,
    array: Option<Res<'_, BlockTextureArray>>,
    looks: Option<Res<'_, GrassLooks>>,
    settings: Res<'_, GrassSettings>,
    mut materials: ResMut<'_, Assets<GrassMaterial>>,
) {
    let (Some(array), Some(_)) = (array, looks) else {
        return;
    };
    let material = materials.add(GrassMaterial {
        base: StandardMaterial {
            base_color: Color::WHITE,
            perceptual_roughness: 1.0,
            reflectance: 0.1,
            alpha_mode: AlphaMode::Mask(0.5),
            // Both faces drawn, both lit with the vertex normal (up): `double_sided` would
            // flip it on back faces and light them as if facing down.
            cull_mode: None,
            double_sided: false,
            ..default()
        },
        extension: GrassExtension {
            textures: array.0.clone(),
            look: GrassLook::new(&settings),
        },
    });
    commands.insert_resource(GrassMaterialHandle(material));
}

/// Applies changed colour values to the material.
fn update_look(
    settings: Res<'_, GrassSettings>,
    handle: Option<Res<'_, GrassMaterialHandle>>,
    mut materials: ResMut<'_, Assets<GrassMaterial>>,
) {
    let Some(handle) = handle else {
        return;
    };
    let look = GrassLook::new(&settings);
    if let Some(mut material) = materials.get_mut(&handle.0)
        && material.extension.look != look
    {
        material.extension.look = look;
    }
}

/// Shader errors only show at runtime: these tests check what the shader shares with Rust as
/// text, like the terrain material's.
#[cfg(test)]
mod tests {
    use game_voxel::{BlockAppearance, BlockAppearances, Face, FaceFlags, FaceTexture};

    use super::*;
    use crate::terrain::textures::DecodedTexture;

    const SOURCE: &str = include_str!("grass.wesl");

    #[test]
    fn shader_bindings_match_the_extension() {
        let source = SOURCE.replace("\r\n", "\n");
        for part in [
            "@binding(100)\nvar block_textures: texture_2d_array<f32>;",
            "@binding(101)\nvar block_sampler: sampler;",
            "@binding(102)\nvar<uniform> grass_look: GrassLook;",
        ] {
            assert!(source.contains(part), "grass.wesl must declare `{part}`");
        }
    }

    /// `GrassLook` in the shader has the Rust struct's fields, in the same order.
    #[test]
    fn shader_look_struct_matches_the_rust_one() {
        let start = SOURCE.find("struct GrassLook {").expect("struct GrassLook");
        let end = start + SOURCE[start..].find('}').expect("end of GrassLook");
        let fields: Vec<&str> = SOURCE[start..end]
            .lines()
            .skip(1)
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with("//"))
            .collect();
        assert_eq!(
            fields,
            [
                "root_value: f32,",
                "tip_value: f32,",
                "tip_warmth: f32,",
                "noise_strength: f32,",
                "noise_scale: f32,",
            ]
        );
    }

    #[test]
    fn the_look_keeps_the_noise_cell_away_from_zero() {
        for scale in [0.0, -3.0, f32::NAN] {
            let look = GrassLook::new(&GrassSettings {
                noise_scale: scale,
                ..GrassSettings::default()
            });
            assert_eq!(look.noise_scale, MIN_NOISE_SCALE, "{scale}");
        }
        assert_eq!(
            GrassLook::new(&GrassSettings::default()).noise_scale,
            GrassSettings::default().noise_scale
        );
    }

    fn texture(name: &str, alpha: u8) -> DecodedTexture {
        DecodedTexture {
            name: name.into(),
            file: format!("{name}.png"),
            width: 32,
            height: 32,
            rgba: [200, 200, 200, alpha].repeat(32 * 32),
        }
    }

    /// The rule finds the grass top's layer and the sprite's; any missing piece turns grass
    /// off with a reason instead of failing.
    #[test]
    fn the_cover_rule_resolves_against_the_textures() {
        let mut top = BlockAppearance::MISSING;
        top.faces[Face::PosY as usize] = FaceTexture {
            layer: 2,
            flags: FaceFlags::TINTED,
        };
        top.tint = [255, 255, 255];
        let appearances = BlockAppearances::new(vec![BlockAppearance::MISSING, top]);
        let looks = BlockLooks::new(appearances.clone());
        let new = |textures| BlockTextures::new(appearances.clone(), textures).unwrap();

        let mut textures = new(vec![texture("dirt", 255), texture("grass_top", 255)]);
        let missing_sprite = cover_looks(&textures, &looks).unwrap_err();
        assert!(missing_sprite.contains("short_grass"), "{missing_sprite}");
        let layer = textures.add_sprite(texture("short_grass", 255)).unwrap();
        let cover = cover_looks(&textures, &looks).unwrap();
        assert_eq!(cover.tint(game_voxel::BlockId(1)), Some([1.0; 3]));
        assert_eq!(cover.sprite().layer, layer);

        let mut clear = new(vec![texture("grass_top", 255)]);
        clear.add_sprite(texture("short_grass", 0)).unwrap();
        assert!(cover_looks(&clear, &looks).is_err());
        let no_top = new(vec![texture("dirt", 255)]);
        assert!(
            cover_looks(&no_top, &looks)
                .unwrap_err()
                .contains("grass_top")
        );
    }
}
