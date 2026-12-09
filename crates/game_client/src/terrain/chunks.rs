//! Chunk meshes: one entity per non-empty chunk, all sharing one material. Built off the main
//! thread as chunks load ([`super::meshing`]), rebuilt within the frame when an edit touches
//! them.

use std::collections::HashMap;
use std::sync::Arc;

use bevy::{
    asset::RenderAssetUsages, camera::visibility::NoCpuCulling, ecs::system::SystemParam,
    mesh::Indices, prelude::*, render::render_resource::PrimitiveTopology, tasks::ComputeTaskPool,
};
use game_sim::VoxelWorld;
use game_voxel::{
    BlockAppearance, BlockAppearances, BlockFlags, BlockId, BlockPos, BlockRegistry, CHUNK_SIZE,
    ChunkMesh, ChunkPos, ChunkStorage, Neighbourhood, PaddedChunk, mesh_greedy,
};

use super::culling::GpuCulling;
use super::material::TerrainMaterial;
use super::meshing::{BuiltMesh, MeshQueue, known_empty, neighbours_ready};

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

    /// The mesh of chunk `pos`, if it has an entity.
    #[cfg(test)]
    pub fn handle(&self, pos: ChunkPos) -> Option<&Handle<Mesh>> {
        self.0.get(&pos).map(|(_, handle)| handle)
    }
}

/// The material shared by every chunk, so draws can be batched. Created at startup by
/// [`super::material`] in the windowed app; absent headless, where meshes are not drawn.
#[derive(Resource)]
pub struct ChunkMaterial(pub Handle<TerrainMaterial>);

/// Marks a chunk's mesh entity (one per chunk with visible faces, [`ChunkEntities`]).
#[derive(Component, Debug, Default)]
pub struct TerrainChunk;

/// What each block looks like, shared with the meshing tasks. Empty by default: every block
/// then shows the missing texture (headless tests); [`build_app`](crate::build_app) inserts
/// the packs' appearances.
#[derive(Resource, Default, Clone)]
pub struct Appearances(pub Arc<BlockLooks>);

impl Appearances {
    pub fn new(appearances: BlockAppearances) -> Self {
        Self(Arc::new(BlockLooks::new(appearances)))
    }
}

/// The packs' block appearances (texture layer and flags per face, tint) and each block's tint
/// in linear light, converted once when they load rather than per vertex (three `powf` each).
#[derive(Debug)]
pub struct BlockLooks {
    appearances: BlockAppearances,
    /// `linear_tints[i]` is the tint of `BlockId(i)`.
    linear_tints: Vec<[f32; 3]>,
    /// Tint of the ids past the end of `appearances` ([`BlockAppearance::MISSING`]'s).
    missing_tint: [f32; 3],
}

impl Default for BlockLooks {
    fn default() -> Self {
        Self::new(BlockAppearances::default())
    }
}

impl BlockLooks {
    pub fn new(appearances: BlockAppearances) -> Self {
        let linear_tints = (0..=u16::MAX)
            .take(appearances.len())
            .map(|id| linear_tint(appearances.get(BlockId(id)).tint))
            .collect();
        Self {
            appearances,
            linear_tints,
            missing_tint: linear_tint(BlockAppearance::MISSING.tint),
        }
    }

    pub fn appearances(&self) -> &BlockAppearances {
        &self.appearances
    }

    /// Tint of `block` in linear light; the missing appearance's (white) past the end, like
    /// [`BlockAppearances::get`].
    pub fn linear_tint(&self, block: BlockId) -> [f32; 3] {
        self.linear_tints
            .get(usize::from(block.0))
            .copied()
            .unwrap_or(self.missing_tint)
    }
}

/// An sRGB tint in linear light, as the vertex colour carries it.
fn linear_tint([r, g, b]: [u8; 3]) -> [f32; 3] {
    let [r, g, b, _] = Color::srgb_u8(r, g, b).to_linear().to_f32_array();
    [r, g, b]
}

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
    /// Whether the GPU frustum-culls meshes; absent headless (`super::culling`).
    culling: Option<Res<'w, GpuCulling>>,
    pub(crate) appearances: Res<'w, Appearances>,
    entities: ResMut<'w, ChunkEntities>,
    pub(crate) queue: ResMut<'w, MeshQueue>,
}

impl ChunkMeshes<'_, '_> {
    /// Rebuilds the meshes of the chunks `positions` now and shows them in this frame: an edit
    /// remeshes its chunk and the neighbours it touches (up to 8) together, so they never show
    /// a seam. They are meshed in parallel on the `ComputeTaskPool` (Bevy's pool for work
    /// that must end within the frame; this call waits for it, and the calling thread helps),
    /// each task reading its 27 chunks straight from `world`, borrowed: the scope ends before
    /// the world can change, so nothing is copied. Cancels any async mesh of these chunks,
    /// sampled before the edit. A chunk [`known_empty`] loses its mesh without meshing; any
    /// other chunk whose neighbours are not all loaded is left as it is (its border faces and
    /// AO would be wrong).
    pub fn remesh_now(
        &mut self,
        positions: impl IntoIterator<Item = ChunkPos>,
        world: &VoxelWorld,
        registry: &BlockRegistry,
    ) {
        let mut jobs = Vec::new();
        for pos in positions {
            if known_empty(world, registry, pos) {
                self.queue.meshed_now(pos);
                self.queue.count_skipped();
                self.apply(pos, None);
            } else if neighbours_ready(world, pos) {
                self.queue.meshed_now(pos);
                jobs.push(pos);
            }
        }
        if jobs.is_empty() {
            return;
        }
        let shared = Arc::clone(&self.appearances.0);
        let looks: &BlockLooks = &shared;
        let built = ComputeTaskPool::get().scope(|scope| {
            for &pos in &jobs {
                scope.spawn(async move {
                    let hood = Neighbourhood::collect(pos, |p| world.chunk(p));
                    (pos, build_mesh(&hood, registry, looks))
                });
            }
        });
        for (pos, mesh) in built {
            self.apply(pos, mesh);
        }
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

    /// Shows `mesh` as the mesh of chunk `pos`, replacing the previous one in place; `None`
    /// removes it. Only an asset insert and an entity spawn or despawn: the mesh was built
    /// off the main thread.
    pub fn apply(&mut self, pos: ChunkPos, mesh: BuiltMesh) {
        let Some(mesh) = mesh else {
            if let Some((entity, _)) = self.entities.0.remove(&pos) {
                // The mesh asset goes with the last handle, dropped with the map entry.
                self.commands.entity(entity).despawn();
            }
            return;
        };
        if let Some((_, handle)) = self.entities.0.get(&pos) {
            // An `Index` id from `Assets::add` is always accepted.
            let _ = self.meshes.insert(handle.id(), mesh);
            return;
        }
        let handle = self.meshes.add(mesh);
        let origin = Vec3::new(pos.x as f32, pos.y as f32, pos.z as f32) * CHUNK_SIZE as f32;
        let mut entity = self.commands.spawn((
            TerrainChunk,
            Mesh3d(handle.clone()),
            Transform::from_translation(origin),
        ));
        // Created at startup, before any mesh is ready; absent headless.
        if let Some(material) = &self.material {
            entity.insert(MeshMaterial3d(material.0.clone()));
        }
        // In the spawn frame, so the chunk is never CPU-culled nor extracted again for it;
        // chunks spawned before the render world answered get it from `super::culling`.
        if self.culling.as_ref().is_some_and(|c| c.is_supported()) {
            entity.insert(NoCpuCulling);
        }
        self.entities.0.insert(pos, (entity.id(), handle));
    }
}

/// The whole job of meshing the centre chunk of `hood`: sampling (34³ reads), greedy meshing
/// and the Bevy mesh, off the main thread (an async task, or a scoped task for an edit).
pub(crate) fn build_mesh(
    hood: &Neighbourhood<&ChunkStorage>,
    registry: &BlockRegistry,
    looks: &BlockLooks,
) -> BuiltMesh {
    let padded = PaddedChunk::from_neighbourhood(hood);
    to_bevy_mesh(mesh_greedy(&padded, registry, looks.appearances()), looks)
}

/// Unloaded chunks read as air: only for chunks outside the world (meshing waits for loaded
/// neighbours), never for collision or aiming. The tests' reference for the meshing paths.
#[cfg(test)]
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

/// The vertex layout of `terrain.wesl` (ADR 0022, ADR 0019 as amended), `None` for a mesh
/// without faces:
/// - `UV_0`: the mesher's tiling coordinates, never rotated (the shader turns the faces
///   flagged `RANDOM_ROTATION` from the world position);
/// - `UV_1`: (texture layer, face flags) as floats, exact integers up to 2^24;
/// - `COLOR`: rgb = the block's tint in linear light (applied only to faces flagged tinted),
///   a = ambient occlusion light factor.
pub(crate) fn to_bevy_mesh(mesh: ChunkMesh, looks: &BlockLooks) -> BuiltMesh {
    if mesh.is_empty() {
        return None;
    }
    let colors: Vec<[f32; 4]> = mesh
        .blocks
        .iter()
        .zip(&mesh.ao)
        .map(|(&block, &ao)| {
            // Soft AO curve for the cartoon look (see the toon-rendering skill).
            let light = 0.55 + 0.45 * f32::from(ao) / 3.0;
            let [r, g, b] = looks.linear_tint(block);
            [r, g, b, light]
        })
        .collect();
    let textures: Vec<[f32; 2]> = mesh
        .textures
        .iter()
        .map(|texture| [f32::from(texture.layer), f32::from(texture.flags.0)])
        .collect();
    Some(
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, mesh.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, mesh.normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, mesh.uvs)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, textures)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
        .with_inserted_indices(Indices::U32(mesh.indices)),
    )
}

#[cfg(test)]
mod tests {
    use bevy::mesh::VertexAttributeValues;
    use game_voxel::{FaceFlags, FaceTexture};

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
        let looks = BlockLooks::new(BlockAppearances::new(vec![BlockAppearance::MISSING, grass]));
        let mesh = ChunkMesh {
            positions: vec![[0.0; 3]; 2],
            normals: vec![[0.0, 1.0, 0.0]; 2],
            uvs: vec![[0.0, 1.0], [1.0, 0.0]],
            ao: vec![3, 0],
            blocks: vec![BlockId(1), BlockId(9)],
            textures: vec![grass.faces[0], BlockAppearance::MISSING.faces[0]],
            indices: vec![0, 1, 0],
        };
        let bevy_mesh = to_bevy_mesh(mesh, &looks).expect("a mesh with a triangle");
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

    #[test]
    fn a_mesh_without_faces_is_none() {
        assert!(to_bevy_mesh(ChunkMesh::default(), &BlockLooks::default()).is_none());
    }

    /// The precomputed tints equal the per-vertex conversion they replace (`Color::srgb_u8` to
    /// linear, three `powf`) within 1e-6, for every channel value and on each channel.
    #[test]
    fn linear_tints_match_the_per_vertex_conversion() {
        let tints: Vec<[u8; 3]> = (0..=255_u8).map(|v| [v, 255 - v, v / 3 * 2]).collect();
        let looks = BlockLooks::new(BlockAppearances::new(
            tints
                .iter()
                .map(|&tint| BlockAppearance {
                    tint,
                    ..BlockAppearance::MISSING
                })
                .collect(),
        ));
        for (id, &[r, g, b]) in tints.iter().enumerate() {
            let block = BlockId(u16::try_from(id).unwrap());
            let [er, eg, eb, _] = Color::srgb_u8(r, g, b).to_linear().to_f32_array();
            let [lr, lg, lb] = looks.linear_tint(block);
            for (got, expected) in [(lr, er), (lg, eg), (lb, eb)] {
                assert!(
                    (got - expected).abs() <= 1e-6,
                    "{block:?}: {got} != {expected}"
                );
            }
        }
        // Past the end of the table: the missing appearance's white.
        assert_eq!(looks.linear_tint(BlockId(256)), [1.0; 3]);
    }
}
