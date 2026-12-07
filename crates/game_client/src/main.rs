//! Bevy game client: cartoon voxel rendering, input, local player prediction,
//! interpolation of remote entities. The client never decides the world state.

mod demo_world;

use bevy::{
    asset::RenderAssetUsages,
    camera_controller::free_camera::{FreeCamera, FreeCameraPlugin},
    mesh::Indices,
    prelude::*,
    render::render_resource::PrimitiveTopology,
};
use game_voxel::{BlockId, CHUNK_SIZE, ChunkMesh, PaddedChunk, mesh_naive};

use demo_world::{DIRT, DemoWorld, GRASS, SAND, STONE};

// Placeholders: remove once the crate actually uses these dependencies.
use game_net as _;
use game_protocol as _;
use game_sim as _;

const SKY: Color = Color::srgb(0.55, 0.78, 0.95);

fn main() {
    App::new()
        .add_plugins((DefaultPlugins, FreeCameraPlugin))
        .insert_resource(ClearColor(SKY))
        .insert_resource(GlobalAmbientLight {
            color: Color::WHITE,
            brightness: 600.0,
            ..default()
        })
        .add_systems(Startup, (spawn_camera_and_light, spawn_demo_chunks))
        .run();
}

fn spawn_camera_and_light(mut commands: Commands<'_, '_>) {
    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(0.0, 40.0, 70.0).looking_at(Vec3::ZERO, Vec3::Y),
        FreeCamera {
            walk_speed: 15.0,
            run_speed: 60.0,
            ..default()
        },
        DistanceFog {
            color: SKY,
            falloff: FogFalloff::Linear {
                start: 90.0,
                end: 250.0,
            },
            ..default()
        },
    ));
    commands.spawn((
        DirectionalLight {
            illuminance: 8_000.0,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(0.0, 0.0, 0.0).looking_to(Vec3::new(-0.4, -1.0, -0.6), Vec3::Y),
    ));
}

// ponytail: generates and meshes everything synchronously at startup (freezes the first
// frame); async meshing with a per-frame upload budget comes with chunk streaming.
fn spawn_demo_chunks(
    mut commands: Commands<'_, '_>,
    mut meshes: ResMut<'_, Assets<Mesh>>,
    mut materials: ResMut<'_, Assets<StandardMaterial>>,
) {
    let world = DemoWorld::generate(4);
    // One material for every chunk, so draws can be batched.
    let material = materials.add(StandardMaterial {
        base_color: Color::WHITE,
        perceptual_roughness: 1.0,
        reflectance: 0.1,
        ..default()
    });
    for &pos in world.chunks.keys() {
        let mesh = mesh_naive(&PaddedChunk::sample(pos, |p| world.block(p)));
        if mesh.is_empty() {
            continue;
        }
        let origin = Vec3::new(pos.x as f32, pos.y as f32, pos.z as f32) * CHUNK_SIZE as f32;
        commands.spawn((
            Mesh3d(meshes.add(to_bevy_mesh(mesh))),
            MeshMaterial3d(material.clone()),
            Transform::from_translation(origin),
        ));
    }
}

fn to_bevy_mesh(mesh: ChunkMesh) -> Mesh {
    let colors: Vec<[f32; 4]> = mesh
        .blocks
        .iter()
        .zip(&mesh.ao)
        .map(|(&block, &ao)| {
            // Soft AO curve for the cartoon look (see the toon-rendering skill).
            let light = 0.55 + 0.45 * f32::from(ao) / 3.0;
            let [r, g, b, _] = block_color(block).to_linear().to_f32_array();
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

// ponytail: hard-coded colours until the block registry carries them.
fn block_color(block: BlockId) -> Color {
    match block {
        GRASS => Color::srgb(0.45, 0.78, 0.33),
        DIRT => Color::srgb(0.58, 0.42, 0.27),
        STONE => Color::srgb(0.55, 0.57, 0.62),
        SAND => Color::srgb(0.93, 0.85, 0.6),
        _ => Color::srgb(1.0, 0.0, 1.0),
    }
}
