//! Chunk meshes: one entity per non-empty chunk, all sharing one material, rebuilt when an
//! edit touches them.

use std::collections::HashMap;

use bevy::{
    asset::RenderAssetUsages, mesh::Indices, prelude::*, render::render_resource::PrimitiveTopology,
};
use game_sim::{Blocks, VoxelWorld};
use game_voxel::{
    BlockFlags, BlockId, BlockPos, BlockRegistry, CHUNK_SIZE, ChunkMesh, ChunkPos, PaddedChunk,
    mesh_naive,
};

/// Mesh entity of each chunk that has visible faces.
#[derive(Resource, Default)]
pub struct ChunkEntities(HashMap<ChunkPos, (Entity, Handle<Mesh>)>);

/// The material shared by every chunk, so draws can be batched.
#[derive(Resource)]
pub struct ChunkMaterial(Handle<StandardMaterial>);

pub fn plugin(app: &mut App) {
    app.init_resource::<ChunkEntities>()
        .add_systems(Startup, mesh_all_chunks);
}

// ponytail: meshes every chunk synchronously at startup (freezes the first frame); async
// meshing with a per-frame upload budget comes with chunk streaming.
fn mesh_all_chunks(
    mut commands: Commands<'_, '_>,
    mut meshes: ResMut<'_, Assets<Mesh>>,
    mut materials: ResMut<'_, Assets<StandardMaterial>>,
    mut entities: ResMut<'_, ChunkEntities>,
    world: Res<'_, VoxelWorld>,
    blocks: Res<'_, Blocks>,
) {
    let material = ChunkMaterial(materials.add(StandardMaterial {
        base_color: Color::WHITE,
        perceptual_roughness: 1.0,
        reflectance: 0.1,
        ..default()
    }));
    let positions: Vec<ChunkPos> = world.chunk_positions().collect();
    for pos in positions {
        remesh(
            pos,
            &world,
            &blocks,
            &mut commands,
            &mut meshes,
            &material,
            &mut entities,
        );
    }
    commands.insert_resource(material);
}

/// Rebuilds the mesh of chunk `pos` in place: the new mesh replaces the old one in the same
/// frame, so neighbours remeshed together never show a seam.
pub fn remesh(
    pos: ChunkPos,
    world: &VoxelWorld,
    registry: &BlockRegistry,
    commands: &mut Commands<'_, '_>,
    meshes: &mut Assets<Mesh>,
    material: &ChunkMaterial,
    entities: &mut ChunkEntities,
) {
    // Unloaded neighbours read as air: border faces show until they load.
    let mesh = mesh_naive(
        &PaddedChunk::sample(pos, |p| block_or_air(world, p)),
        registry,
    );
    match (entities.0.get(&pos), mesh.is_empty()) {
        (Some((_, handle)), false) => {
            // An `Index` id from `Assets::add` is always accepted.
            let _ = meshes.insert(handle.id(), to_bevy_mesh(mesh, registry));
        }
        (Some(&(entity, _)), true) => {
            commands.entity(entity).despawn();
            entities.0.remove(&pos);
        }
        (None, false) => {
            let handle = meshes.add(to_bevy_mesh(mesh, registry));
            let origin = Vec3::new(pos.x as f32, pos.y as f32, pos.z as f32) * CHUNK_SIZE as f32;
            let entity = commands
                .spawn((
                    Mesh3d(handle.clone()),
                    MeshMaterial3d(material.0.clone()),
                    Transform::from_translation(origin),
                ))
                .id();
            entities.0.insert(pos, (entity, handle));
        }
        (None, true) => {}
    }
}

/// Unloaded chunks read as air: fine for meshing, never for collision or aiming.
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
