//! Chunk meshes: one entity per non-empty chunk, all sharing one material. Built off the main
//! thread as chunks load ([`super::meshing`]), rebuilt synchronously when an edit touches them.

use std::collections::HashMap;
use std::sync::Arc;

use bevy::{
    asset::RenderAssetUsages, ecs::system::SystemParam, mesh::Indices, prelude::*,
    render::render_resource::PrimitiveTopology,
};
use game_sim::VoxelWorld;
use game_voxel::{
    BlockAppearances, BlockFlags, BlockId, BlockPos, BlockRegistry, CHUNK_SIZE, ChunkMesh,
    ChunkPos, PaddedChunk, mesh_greedy,
};

use super::material::TerrainMaterial;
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

/// The material shared by every chunk, so draws can be batched. Created at startup by
/// [`super::material`] in the windowed app; absent headless, where meshes are not drawn.
#[derive(Resource)]
pub struct ChunkMaterial(pub Handle<TerrainMaterial>);

/// What each block looks like (texture layer and flags per face), shared with the meshing
/// tasks. Empty by default: every block then shows the missing texture (headless tests);
/// [`build_app`](crate::build_app) inserts the packs' appearances.
#[derive(Resource, Default, Clone)]
pub struct Appearances(pub Arc<BlockAppearances>);

pub fn plugin(app: &mut App) {
    app.init_resource::<ChunkEntities>()
        .init_resource::<Appearances>();
}

/// Everything that puts chunk meshes in the scene: used by the async upload and by edits.
#[derive(SystemParam)]
pub struct ChunkMeshes<'w, 's> {
    commands: Commands<'w, 's>,
    meshes: ResMut<'w, Assets<Mesh>>,
    material: Option<Res<'w, ChunkMaterial>>,
    pub(crate) appearances: Res<'w, Appearances>,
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
        let mesh = mesh_greedy(
            &PaddedChunk::sample(pos, |p| block_or_air(world, p)),
            registry,
            &self.appearances.0,
        );
        self.apply(pos, mesh);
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
    pub fn apply(&mut self, pos: ChunkPos, mesh: ChunkMesh) {
        match (self.entities.0.get(&pos), mesh.is_empty()) {
            (Some((_, handle)), false) => {
                // An `Index` id from `Assets::add` is always accepted.
                let _ = self
                    .meshes
                    .insert(handle.id(), to_bevy_mesh(mesh, &self.appearances.0));
            }
            (Some(&(entity, _)), true) => {
                self.commands.entity(entity).despawn();
                self.entities.0.remove(&pos);
            }
            (None, false) => {
                let handle = self.meshes.add(to_bevy_mesh(mesh, &self.appearances.0));
                let origin =
                    Vec3::new(pos.x as f32, pos.y as f32, pos.z as f32) * CHUNK_SIZE as f32;
                let mut entity = self
                    .commands
                    .spawn((Mesh3d(handle.clone()), Transform::from_translation(origin)));
                // Created at startup, before any mesh is ready; absent headless.
                if let Some(material) = &self.material {
                    entity.insert(MeshMaterial3d(material.0.clone()));
                }
                self.entities.0.insert(pos, (entity.id(), handle));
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

/// The vertex layout of `terrain.wesl` (ADR 0022, ADR 0019 as amended):
/// - `UV_0`: the mesher's tiling coordinates, never rotated (the shader turns the faces
///   flagged `RANDOM_ROTATION` from the world position);
/// - `UV_1`: (texture layer, face flags) as floats, exact integers up to 2^24;
/// - `COLOR`: rgb = the block's tint in linear light (applied only to faces flagged tinted),
///   a = ambient occlusion light factor.
fn to_bevy_mesh(mesh: ChunkMesh, appearances: &BlockAppearances) -> Mesh {
    let colors: Vec<[f32; 4]> = mesh
        .blocks
        .iter()
        .zip(&mesh.ao)
        .map(|(&block, &ao)| {
            // Soft AO curve for the cartoon look (see the toon-rendering skill).
            let light = 0.55 + 0.45 * f32::from(ao) / 3.0;
            let [r, g, b] = appearances.get(block).tint;
            let [r, g, b, _] = Color::srgb_u8(r, g, b).to_linear().to_f32_array();
            [r, g, b, light]
        })
        .collect();
    let textures: Vec<[f32; 2]> = mesh
        .textures
        .iter()
        .map(|texture| [f32::from(texture.layer), f32::from(texture.flags.0)])
        .collect();
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, mesh.positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, mesh.normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, mesh.uvs)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, textures)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
    .with_inserted_indices(Indices::U32(mesh.indices))
}

#[cfg(test)]
mod tests {
    use bevy::mesh::VertexAttributeValues;
    use game_voxel::{BlockAppearance, FaceFlags, FaceTexture};

    use super::*;

    #[test]
    fn vertices_carry_uvs_layer_flags_tint_and_ao() {
        let grass = BlockAppearance {
            faces: [FaceTexture {
                layer: 7,
                flags: FaceFlags::TINTED,
            }; 6],
            tint: [255, 0, 0],
            random_rotation: [false; 6],
        };
        let appearances = BlockAppearances::new(vec![BlockAppearance::MISSING, grass]);
        let mesh = ChunkMesh {
            positions: vec![[0.0; 3]; 2],
            normals: vec![[0.0, 1.0, 0.0]; 2],
            uvs: vec![[0.0, 1.0], [1.0, 0.0]],
            ao: vec![3, 0],
            blocks: vec![BlockId(1), BlockId(9)],
            textures: vec![grass.faces[0], BlockAppearance::MISSING.faces[0]],
            indices: vec![0, 1, 0],
        };
        let bevy_mesh = to_bevy_mesh(mesh, &appearances);
        let attribute = |id| bevy_mesh.attribute(id).unwrap();
        let VertexAttributeValues::Float32x2(uvs) = attribute(Mesh::ATTRIBUTE_UV_0) else {
            panic!("UV_0 is not Float32x2");
        };
        assert_eq!(uvs, &[[0.0, 1.0], [1.0, 0.0]]);
        let VertexAttributeValues::Float32x2(textures) = attribute(Mesh::ATTRIBUTE_UV_1) else {
            panic!("UV_1 is not Float32x2");
        };
        assert_eq!(textures, &[[7.0, 1.0], [0.0, 0.0]]);
        let VertexAttributeValues::Float32x4(colors) = attribute(Mesh::ATTRIBUTE_COLOR) else {
            panic!("COLOR is not Float32x4");
        };
        // Red tint (linear), open corner; an unknown id is untinted white, fully occluded.
        assert_eq!(colors[0], [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(colors[1], [1.0, 1.0, 1.0, 0.55]);
    }
}
