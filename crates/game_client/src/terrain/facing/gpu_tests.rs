//! The sides turned away, left out for real: the picture is the one of a camera that is given every
//! face, in the very frame it goes from a chunk to the next and when a mesh is replaced. Ignored by
//! default (it needs a GPU):
//!
//! ```sh
//! cargo nextest run --workspace --run-ignored only -E "test(gpu_tests)"
//! ```

use std::sync::{Arc, Mutex};
use std::time::Duration;

use bevy::asset::RenderAssetUsages;
use bevy::camera::RenderTarget;
use bevy::diagnostic::DiagnosticsStore;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::RenderPlugin;
use bevy::render::diagnostic::RenderDiagnosticsPlugin;
use bevy::render::pipelined_rendering::PipelinedRenderingPlugin;
use bevy::render::render_resource::TextureFormat;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use bevy::window::ExitCondition;
use bevy::winit::WinitPlugin;
use game_voxel::{CHUNK_SIZE, ChunkPos, Face};

use super::order::{Runs, arrange};
use super::{Sides, SkipsTurned};
use crate::terrain::vertex::POSITION_BITS;
use crate::video_options::VideoSettings;

/// From outside the chunks into them and out on the other side, each in another chunk than the
/// last, looking at their middle or, in it, ahead.
const WALK: [[f32; 3]; 7] = [
    [-70.0, 40.0, -60.0],
    [-20.0, 70.0, -40.0],
    [16.0, 20.0, -20.0],
    [31.9, 33.0, 10.0],
    [32.1, 31.0, 70.0],
    [120.0, -20.0, 60.0],
    [48.0, 150.0, 48.0],
];

/// Boxes in chunk `chunk`, each side of each in its colour, and where the runs of its indices end
/// when they are put in runs.
fn boxes(chunk: ChunkPos, seed: u32, runs: bool) -> (Mesh, Option<Runs>) {
    let mut state = seed
        .wrapping_add((chunk.x + 7 * chunk.y + 49 * chunk.z).unsigned_abs())
        .wrapping_mul(0x9E37_79B9)
        | 1;
    let mut roll = |below: u32| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state % below
    };
    let (mut positions, mut normals, mut colors) = (Vec::new(), Vec::new(), Vec::new());
    let (mut packed, mut indices) = (Vec::new(), Vec::new());
    for _ in 0..30 {
        let low = [0; 3].map(|_| roll(26));
        let size = [0; 3].map(|_| 1 + roll(6));
        for face in Face::ALL {
            let color = [0; 3].map(|_| 0.2 + roll(80) as f32 / 100.0);
            let normal = Vec3::from_array(face.offset().map(|c| c as f32));
            let axis = face as usize / 2;
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            let first = positions.len() as u32;
            for [along_u, along_v] in [[0, 0], [1, 0], [1, 1], [0, 1]] {
                let mut corner = low;
                corner[axis] += size[axis] * (face as u32 % 2);
                corner[u] += size[u] * along_u;
                corner[v] += size[v] * along_v;
                positions.push(corner.map(|c| c as f32));
                normals.push(normal.to_array());
                colors.push([color[0], color[1], color[2], 1.0]);
                let [x, y, z] = corner.map(|c| 16 * c);
                let place = x | y << POSITION_BITS | z << (2 * POSITION_BITS);
                packed.push([place, face as u32, 0]);
            }
            // Counter-clockwise from outside.
            let corners = if face as u32 % 2 == 1 {
                [0, 1, 2, 0, 2, 3]
            } else {
                [0, 2, 1, 0, 3, 2]
            };
            indices.extend(corners.map(|corner| first + corner));
        }
    }
    let (indices, runs) = if runs {
        let (indices, runs) = arrange(&indices, &packed);
        (indices, Some(runs))
    } else {
        (indices, None)
    };
    let mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
    .with_inserted_indices(Indices::U32(indices));
    (mesh, runs)
}

/// Three chunks of boxes along each axis, and a camera.
fn scene(skip_turned: bool) -> (App, Entity, Handle<Image>, Vec<(Entity, ChunkPos)>) {
    let mut app = App::new();
    app.add_plugins((
        DefaultPlugins
            .set(WindowPlugin {
                primary_window: None,
                exit_condition: ExitCondition::DontExit,
                ..default()
            })
            .set(RenderPlugin {
                synchronous_pipeline_compilation: true,
                ..default()
            })
            .disable::<WinitPlugin>()
            .disable::<PipelinedRenderingPlugin>(),
        RenderDiagnosticsPlugin,
    ))
    .insert_resource(VideoSettings {
        skip_turned,
        ..default()
    })
    .add_plugins(super::plugin);
    app.finish();
    app.cleanup();
    assert_eq!(app.world().contains_resource::<SkipsTurned>(), skip_turned);
    let world = app.world_mut();
    let image = Image::new_target_texture(640, 360, TextureFormat::Rgba8UnormSrgb, None);
    let target = world.resource_mut::<Assets<Image>>().add(image);
    let material = world
        .resource_mut::<Assets<StandardMaterial>>()
        .add(StandardMaterial {
            unlit: true,
            ..default()
        });
    let mut chunks = Vec::new();
    for x in 0..3 {
        for y in 0..3 {
            for z in 0..3 {
                let chunk = ChunkPos::new(x, y, z);
                let (mesh, runs) = boxes(chunk, 1, skip_turned);
                let mesh = world.resource_mut::<Assets<Mesh>>().add(mesh);
                let origin = Vec3::new(x as f32, y as f32, z as f32) * CHUNK_SIZE as f32;
                let mut entity = world.spawn((
                    Mesh3d(mesh),
                    MeshMaterial3d(material.clone()),
                    Transform::from_translation(origin),
                ));
                if let Some(runs) = runs {
                    entity.insert(Sides { chunk, runs });
                }
                chunks.push((entity.id(), chunk));
            }
        }
    }
    let camera = world
        .spawn((
            Camera3d::default(),
            RenderTarget::Image(target.clone().into()),
            Msaa::Off,
            bevy::core_pipeline::tonemapping::Tonemapping::None,
            look(WALK[0]),
        ))
        .id();
    (app, camera, target, chunks)
}

fn look(from: [f32; 3]) -> Transform {
    Transform::from_translation(Vec3::from_array(from))
        .looking_at(Vec3::new(48.0, 47.0, 49.0), Vec3::X)
}

/// The next frame drawn.
pub(in crate::terrain) fn shot(app: &mut App, target: &Handle<Image>) -> Vec<u8> {
    let taken = Arc::new(Mutex::new(None));
    let slot = Arc::clone(&taken);
    app.world_mut()
        .spawn(Screenshot::image(target.clone()))
        .observe(move |shot: On<'_, '_, ScreenshotCaptured>| {
            *slot.lock().unwrap() = shot.image.clone().try_into_dynamic().ok();
        });
    for _ in 0..200 {
        app.update();
        if let Some(image) = taken.lock().unwrap().take() {
            return image.into_rgba8().into_raw();
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("no picture");
}

/// The pictures of the walk, each of the first frame from its place, then one where half of the
/// meshes were replaced; and the vertices of a frame of its start, where the card counts them.
fn walk(skip_turned: bool) -> (Vec<Vec<u8>>, Option<f64>) {
    let (mut app, camera, target, chunks) = scene(skip_turned);
    // The pipelines are made, then the counts come back a few frames late.
    for _ in 0..60 {
        app.update();
        std::thread::sleep(Duration::from_millis(10));
    }
    let store = app.world().resource::<DiagnosticsStore>();
    let vertices = store
        .iter()
        .filter(|diagnostic| {
            let path = diagnostic.path().as_str();
            path.contains("opaque_pass") && path.ends_with("/vertex_shader_invocations")
        })
        .find_map(|diagnostic| Some(diagnostic.measurement()?.value));
    let mut pictures: Vec<Vec<u8>> = WALK
        .iter()
        .map(|&from| {
            *app.world_mut().get_mut::<Transform>(camera).unwrap() = look(from);
            shot(&mut app, &target)
        })
        .collect();
    for &(entity, chunk) in chunks.iter().step_by(2) {
        let (mesh, runs) = boxes(chunk, 2, skip_turned);
        let world = app.world_mut();
        let id = world.get::<Mesh3d>(entity).unwrap().id();
        world
            .resource_mut::<Assets<Mesh>>()
            .insert(id, mesh)
            .unwrap();
        if let Some(runs) = runs {
            world.entity_mut(entity).insert(Sides { chunk, runs });
        }
    }
    // Shown at the latest the frame after.
    app.update();
    pictures.push(shot(&mut app, &target));
    (pictures, vertices)
}

#[test]
#[ignore = "needs a GPU"]
fn what_faces_away_is_left_out_and_nothing_of_the_picture_changes() {
    let (all, all_vertices) = walk(false);
    let (fewer, fewer_vertices) = walk(true);
    for (at, (all, fewer)) in all.iter().zip(&fewer).enumerate() {
        let texels = all.as_chunks::<4>().0;
        assert!(
            texels.iter().any(|texel| texel != &texels[0]),
            "nothing drawn"
        );
        let differing = texels
            .iter()
            .zip(fewer.as_chunks::<4>().0)
            .filter(|(a, b)| a != b)
            .count();
        assert_eq!(differing, 0, "{differing} texels differ, picture {at}");
    }
    assert_ne!(all[6], all[7], "the meshes were replaced");
    if let (Some(all), Some(fewer)) = (all_vertices, fewer_vertices) {
        assert!(
            fewer < all * 0.75,
            "{fewer} vertices of {all}: nothing left out"
        );
    }
}
