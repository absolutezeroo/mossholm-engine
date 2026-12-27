//! Keeps the pipelines of both vertex layouts ready (ADR 0090).
//!
//! Bevy makes a pipeline when something first needs it, on other threads, and draws nothing with it
//! until it is made. A chunk's mesh goes from the lighter vertices to the full ones when a first light
//! is lit in it (`vertex::looks`): in a world without any, its pipeline would not be there, and the
//! chunk would be gone for as long as the card's driver takes to make it. So a face of no size, which
//! no pixel shows, stands in the scene from the start for each layout of each material whose meshes
//! change layout: its pipelines are asked for with the first frame, and again when a setting (the
//! anti-aliasing) changes them all.

use bevy::camera::visibility::NoFrustumCulling;
use bevy::mesh::{Indices, VertexAttributeValues};
use bevy::prelude::*;
use bevy::render::render_resource::PrimitiveTopology;

use super::chunks::{ChunkMaterial, CutoutMaterial};
use super::material::create_material;
use super::vertex::TERRAIN_VERTEX;
use super::vertex::looks::LIGHT_VERTEX;

/// A face of no size, there for its pipeline alone.
#[derive(Component, Debug)]
pub struct KeepsReady;

pub fn plugin(app: &mut App) {
    app.add_systems(Startup, keep_ready.after(create_material));
}

fn keep_ready(
    mut commands: Commands<'_, '_>,
    meshes: Option<ResMut<'_, Assets<Mesh>>>,
    chunk: Option<Res<'_, ChunkMaterial>>,
    cutout: Option<Res<'_, CutoutMaterial>>,
) {
    let (Some(mut meshes), Some(chunk), Some(cutout)) = (meshes, chunk, cutout) else {
        return;
    };
    let layouts = [
        (
            TERRAIN_VERTEX,
            VertexAttributeValues::Uint32x3(vec![[0; 3]; 4]),
        ),
        (
            LIGHT_VERTEX,
            VertexAttributeValues::Uint32x2(vec![[0; 2]; 4]),
        ),
    ];
    for (attribute, corners) in layouts {
        let mesh = Mesh::new(PrimitiveTopology::TriangleList, default())
            .with_inserted_attribute(attribute, corners)
            .with_inserted_indices(Indices::U16(vec![0, 1, 2, 0, 2, 3]));
        let mesh = meshes.add(mesh);
        for material in [&chunk.0, &cutout.0] {
            commands.spawn((
                KeepsReady,
                Mesh3d(mesh.clone()),
                MeshMaterial3d(material.clone()),
                // Wherever the camera looks, and it has no bounds to be culled by.
                NoFrustumCulling,
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::material::TerrainMaterial;
    use super::*;

    /// One of each layout for each material whose meshes change layout, and nothing headless.
    #[test]
    fn each_layout_of_each_material_is_kept_ready() {
        let mut app = App::new();
        app.add_systems(Update, keep_ready);
        app.update();
        let count = |app: &mut App| {
            let mut kept = app
                .world_mut()
                .query_filtered::<(&Mesh3d, &MeshMaterial3d<TerrainMaterial>), With<KeepsReady>>();
            let kept = kept.iter(app.world());
            let kept: std::collections::HashSet<_> = kept
                .map(|(mesh, material)| (mesh.0.id(), material.0.id()))
                .collect();
            kept.len()
        };
        assert_eq!(count(&mut app), 0, "headless");

        let materials = Assets::<TerrainMaterial>::default();
        app.init_resource::<Assets<Mesh>>()
            .insert_resource(ChunkMaterial(materials.reserve_handle()))
            .insert_resource(CutoutMaterial(materials.reserve_handle()));
        app.update();
        assert_eq!(count(&mut app), 4);
    }
}
