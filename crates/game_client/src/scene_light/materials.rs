//! The look of the shading, in every lit material: the terrain's, the characters', the skins' and the
//! particles', with the brightness the player chose.

use bevy::prelude::*;

use crate::character::material::{CharacterMaterial, CharacterMaterials};
use crate::character::skin_material::{SkinLooks, SkinMaterial};
use crate::shading::lighting::WritesLook;
use crate::shading::particles::{ParticleDrawing, ParticleMaterial};
use crate::shading::{ShadingLook, ShadingSettings};
use crate::terrain::chunks::{ChunkMaterial, CutoutMaterial, TranslucentMaterial};
use crate::terrain::far::FarMaterial;
use crate::terrain::material::TerrainMaterial;
use crate::video_options::VideoSettings;

pub(super) fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        sync_materials
            .in_set(WritesLook)
            .in_set(crate::schedule::ClientSet::Scene)
            .after(crate::character::looks::write_looks),
    );
}

/// Writes the current [`ShadingLook`] into the terrain and character materials when it
/// differs (compared through `Deref` first: a write through `DerefMut` marks the material
/// changed and re-specializes its entities). Materials not created yet are skipped; the
/// character materials are the few of [`CharacterMaterials`] (one per source material).
pub fn sync_materials(
    (settings, video): (Res<'_, ShadingSettings>, Option<Res<'_, VideoSettings>>),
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
    (particles, particle_materials): (
        Option<Res<'_, ParticleDrawing>>,
        Option<ResMut<'_, Assets<ParticleMaterial>>>,
    ),
) {
    let brightness = video.map_or(0.0, |video| video.brightness);
    let look = ShadingLook::new(&settings).seen_with(brightness);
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
    if let (Some(particles), Some(mut materials)) = (particles, particle_materials) {
        for handle in &particles.materials {
            if materials
                .get(handle)
                .is_some_and(|material| material.shading != look)
                && let Some(mut material) = materials.get_mut(handle)
            {
                material.shading = look;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
                    frame_light: Handle::default(),
                    tints: Handle::default(),
                    drawn_mask: Handle::default(),
                    frames: Handle::default(),
                    moving_boxes: Handle::default(),
                    moving_poses: Handle::default(),
                    model_corners: Handle::default(),
                    far: false,
                    heat: false,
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

        // The player's brightness goes with the world's look, and changes in the running game.
        app.insert_resource(VideoSettings {
            brightness: 0.5,
            ..VideoSettings::default()
        });
        app.update();
        assert_eq!(
            (shading(&app).brightness, shading(&app).darkness),
            (0.5, 0.2)
        );
    }
}
