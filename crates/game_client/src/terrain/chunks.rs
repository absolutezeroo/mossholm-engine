//! Chunk meshes: one entity per non-empty chunk, all sharing one material. Built off the main
//! thread as chunks load ([`super::meshing`]), rebuilt synchronously when an edit touches them.

use std::collections::HashMap;

use bevy::{
    asset::RenderAssetUsages, ecs::system::SystemParam, mesh::Indices, prelude::*,
    render::render_resource::PrimitiveTopology,
};
use game_sim::VoxelWorld;
use game_voxel::{
    BlockFlags, BlockId, BlockPos, BlockRegistry, CHUNK_SIZE, ChunkMesh, ChunkPos, PaddedChunk,
    mesh_naive,
};

use super::meshing::{MeshQueue, neighbours_ready};

/// Mesh entity of each chunk that has visible faces.
#[derive(Resource, Default)]
pub struct ChunkEntities(HashMap<ChunkPos, (Entity, Handle<Mesh>)>);

impl ChunkEntities {
    /// Number of chunks that currently have a mesh entity.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Chunks that currently have a mesh entity.
    #[cfg(test)]
    pub fn positions(&self) -> impl Iterator<Item = ChunkPos> + '_ {
        self.0.keys().copied()
    }
}

/// The material shared by every chunk, so draws can be batched.
#[derive(Resource)]
pub struct ChunkMaterial(Handle<StandardMaterial>);

pub fn plugin(app: &mut App) {
    app.init_resource::<ChunkEntities>()
        .add_systems(Startup, create_material);
}

fn create_material(
    mut commands: Commands<'_, '_>,
    mut materials: ResMut<'_, Assets<StandardMaterial>>,
) {
    commands.insert_resource(ChunkMaterial(materials.add(StandardMaterial {
        base_color: Color::WHITE,
        perceptual_roughness: 1.0,
        reflectance: 0.1,
        ..default()
    })));
}

/// Everything that puts chunk meshes in the scene: used by the async upload and by edits.
#[derive(SystemParam)]
pub struct ChunkMeshes<'w, 's> {
    commands: Commands<'w, 's>,
    meshes: ResMut<'w, Assets<Mesh>>,
    material: Option<Res<'w, ChunkMaterial>>,
    entities: ResMut<'w, ChunkEntities>,
    pub(crate) queue: ResMut<'w, MeshQueue>,
}

impl ChunkMeshes<'_, '_> {
    /// Rebuilds the mesh of chunk `pos` now, on the main thread: an edit remeshes its chunk
    /// and the neighbours it touches in the same frame, so they never show a seam. Cancels
    /// any async mesh of `pos`, which was sampled before the edit. A chunk whose neighbours
    /// are not all loaded keeps no mesh (its border faces and AO would be wrong).
    pub fn remesh_now(&mut self, pos: ChunkPos, world: &VoxelWorld, registry: &BlockRegistry) {
        if !neighbours_ready(world, pos) {
            return;
        }
        self.queue.meshed_now(pos);
        let mesh = mesh_naive(
            &PaddedChunk::sample(pos, |p| block_or_air(world, p)),
            registry,
        );
        self.apply(pos, mesh, registry);
    }

    /// Chunk `pos` was unloaded: removes its mesh and drops its queued or running work.
    /// Neighbours keep their meshes (their faces against it stay drawn).
    // ponytail: a kept neighbour mesh can no longer be rebuilt (edits and async results need
    // all 26 neighbours), so an edit there stays invisible; drop neighbour meshes on unload if
    // streaming (S1, S2) makes it visible.
    pub fn unload(&mut self, pos: ChunkPos) {
        self.queue.chunk_unloaded(pos);
        if let Some((entity, _)) = self.entities.0.remove(&pos) {
            // The mesh asset goes with the last handle, dropped with the map entry.
            self.commands.entity(entity).despawn();
        }
    }

    /// Shows `mesh` as the mesh of chunk `pos`, replacing the previous one in place.
    pub fn apply(&mut self, pos: ChunkPos, mesh: ChunkMesh, registry: &BlockRegistry) {
        match (self.entities.0.get(&pos), mesh.is_empty()) {
            (Some((_, handle)), false) => {
                // An `Index` id from `Assets::add` is always accepted.
                let _ = self
                    .meshes
                    .insert(handle.id(), to_bevy_mesh(mesh, registry));
            }
            (Some(&(entity, _)), true) => {
                self.commands.entity(entity).despawn();
                self.entities.0.remove(&pos);
            }
            (None, false) => {
                // Created at startup, before any mesh is ready.
                let Some(material) = &self.material else {
                    return;
                };
                let handle = self.meshes.add(to_bevy_mesh(mesh, registry));
                let origin =
                    Vec3::new(pos.x as f32, pos.y as f32, pos.z as f32) * CHUNK_SIZE as f32;
                let entity = self
                    .commands
                    .spawn((
                        Mesh3d(handle.clone()),
                        MeshMaterial3d(material.0.clone()),
                        Transform::from_translation(origin),
                    ))
                    .id();
                self.entities.0.insert(pos, (entity, handle));
            }
            (None, true) => {}
        }
    }
}

/// Unloaded chunks read as air: only for chunks outside the world (meshing waits for loaded
/// neighbours), never for collision or aiming.
pub fn block_or_air(world: &VoxelWorld, pos: BlockPos) -> BlockId {
    world.block(pos).unwrap_or(BlockId::AIR)
}

/// Whether `pos` stops movement and the camera: `None` (unknown) in an unloaded chunk, so
/// rays stop there.
pub fn is_solid(world: &VoxelWorld, registry: &BlockRegistry, pos: BlockPos) -> Option<bool> {
    world
        .block(pos)
        .map(|block| registry.is(block, BlockFlags::SOLID))
}

/// Whether the crosshair can select `pos`: any block but air (a flower is targetable even if
/// it is not solid). `None` in an unloaded chunk.
pub fn is_targetable(world: &VoxelWorld, pos: BlockPos) -> Option<bool> {
    world.block(pos).map(|block| block != BlockId::AIR)
}

fn to_bevy_mesh(mesh: ChunkMesh, registry: &BlockRegistry) -> Mesh {
    let colors: Vec<[f32; 4]> = mesh
        .blocks
        .iter()
        .zip(&mesh.ao)
        .map(|(&block, &ao)| {
            // Soft AO curve for the cartoon look (see the toon-rendering skill).
            let light = 0.55 + 0.45 * f32::from(ao) / 3.0;
            let [r, g, b, _] = block_color(registry, block).to_linear().to_f32_array();
            [r * light, g * light, b * light, 1.0]
        })
        .collect();
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, mesh.positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, mesh.normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
    .with_inserted_indices(Indices::U32(mesh.indices))
}

/// Colour from the block's content definition; magenta for an id without definition
/// (removed pack), so missing content is obvious.
fn block_color(registry: &BlockRegistry, block: BlockId) -> Color {
    registry
        .color(block)
        .map_or(Color::srgb(1.0, 0.0, 1.0), |[r, g, b]| {
            Color::srgb_u8(r, g, b)
        })
}
