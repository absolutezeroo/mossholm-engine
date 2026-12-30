//! The terrain material drawn for real, into an image, without a window: shader errors show
//! only once a GPU compiles the shader. Ignored by default (it needs a GPU); after touching a
//! terrain shader or its bindings:
//!
//! ```sh
//! cargo nextest run --workspace --run-ignored only -E "test(gpu_tests)"
//! ```

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bevy::camera::{RenderTarget, ScalingMode};
use bevy::image::ImageSampler;
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;
use bevy::render::pipelined_rendering::PipelinedRenderingPlugin;
use bevy::render::render_resource::{
    CachedPipelineState, PipelineCache, PipelineDescriptor, TextureFormat,
};
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use bevy::render::{RenderApp, RenderPlugin};
use bevy::time::TimeUpdateStrategy;
use bevy::window::ExitCondition;
use bevy::winit::WinitPlugin;
use game_voxel::Face;

use super::chunks::ChunkMaterial;
use super::vertex::{TERRAIN_VERTEX, TerrainVertex};
use crate::block_textures::TEXTURE_SIZE;
use crate::video_options::VideoSettings;

const SIDE: u32 = TEXTURE_SIZE;
/// The textures drawn side by side, one block each.
const DRAWN: [&str; 6] = [
    "conveyor_belt_top",
    "lava_still",
    "stone",
    "fan_front",
    "fan_front",
    "fan_front",
];

/// The top faces of blocks `x = 0..`, one per layer, fully lit by the sky.
fn tops(layers: &[u16]) -> Mesh {
    let (mut vertices, mut indices) = (Vec::new(), Vec::new());
    for (x, &layer) in layers.iter().enumerate() {
        let (x, first) = (u16::try_from(x).unwrap(), vertices.len() as u32);
        for (dx, z) in [(0, 0), (0, 1), (1, 1), (1, 0)] {
            let vertex = TerrainVertex {
                sixteenths: [(x + dx) * 16, 16, z * 16],
                face: Face::PosY,
                ao: 3,
                flags: 0,
                layer,
                tint: 0,
                light: [0, 0, 0, 255],
            };
            vertices.push(vertex.pack());
        }
        indices.extend([0, 1, 2, 0, 2, 3].map(|i| first + i));
    }
    Mesh::new(PrimitiveTopology::TriangleList, default())
        .with_inserted_attribute(TERRAIN_VERTEX, VertexAttributeValues::Uint32x3(vertices))
        .with_inserted_indices(Indices::U32(indices))
}

/// The picture the camera draws now, RGBA8 rows from the top.
fn picture(app: &mut App, target: &Handle<Image>) -> Vec<u8> {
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

/// The square of block `x` in a picture.
fn square(picture: &[u8], x: u32) -> Vec<[u8; 3]> {
    let width = SIDE * DRAWN.len() as u32;
    (0..SIDE)
        .flat_map(|row| (0..SIDE).map(move |column| (row * width + x * SIDE + column) * 4))
        .map(|at| {
            let at = at as usize;
            [picture[at], picture[at + 1], picture[at + 2]]
        })
        .collect()
}

/// Which frame of the shipped strip `name` a square shows, within a rounding of each texel.
fn frame_shown(name: &str, square: &[[u8; 3]]) -> Option<usize> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../content/mossholm_survival/assets/textures/blocks/{name}.png"
    ));
    let strip = image::open(path).unwrap().into_rgba8().into_raw();
    strip
        .as_chunks::<{ (SIDE * SIDE * 4) as usize }>()
        .0
        .iter()
        .position(|frame| {
            frame
                .as_chunks::<4>()
                .0
                .iter()
                .zip(square)
                .all(|(texel, shown)| (0..3).all(|c| texel[c].abs_diff(shown[c]) <= 2))
        })
}

/// What stands between the scene and the picture, for a failure's message.
fn state_of(app: &mut App) -> Vec<String> {
    let mut seen: Vec<String> = app
        .world_mut()
        .query_filtered::<(&ViewVisibility, Option<&bevy::camera::primitives::Aabb>), With<Mesh3d>>(
        )
        .iter(app.world())
        .map(|(visible, bounds)| format!("mesh: in view {}, {bounds:?}", visible.get()))
        .collect();
    let cache = app.sub_app(RenderApp).world().resource::<PipelineCache>();
    seen.extend(cache.pipelines().map(|pipeline| {
        let state = match &pipeline.state {
            CachedPipelineState::Queued => "queued".to_owned(),
            CachedPipelineState::Creating(_) => "being made".to_owned(),
            CachedPipelineState::Ok(_) => "ready".to_owned(),
            CachedPipelineState::Err(error) => format!("{error}"),
        };
        let label = match &pipeline.descriptor {
            PipelineDescriptor::RenderPipelineDescriptor(render) => format!("{:?}", render.label),
            PipelineDescriptor::ComputePipelineDescriptor(compute) => {
                format!("{:?}", compute.label)
            }
            PipelineDescriptor::MeshPipelineDescriptor(mesh) => format!("{:?}", mesh.label),
        };
        format!("pipeline {label}: {state}")
    }));
    seen
}

#[test]
#[ignore = "needs a GPU"]
fn the_terrain_shader_draws_the_animations() {
    let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
    let mut textures = crate::content::load_block_textures(content).unwrap();
    let _ = std::mem::take(&mut textures.pack);
    let layers = DRAWN.map(|name| {
        let layer = textures.layer_of(&format!("mossholm_survival:{name}"));
        layer.unwrap()
    });

    let mut app = App::new();
    app.add_plugins(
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
    )
    .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(5)))
    .insert_resource(textures)
    .init_resource::<crate::shading::ShadingSettings>()
    .init_resource::<game_sim::Bodies>()
    .insert_resource(super::far::mask::DrawnMask::new(1))
    .add_plugins((
        crate::shading::frame_light::plugin,
        crate::shading::lighting::plugin,
        super::far::mask::view_plugin,
        super::material::plugin,
    ));
    app.finish();
    app.cleanup();
    app.update();

    let width = SIDE * DRAWN.len() as u32;
    let mut image = Image::new_target_texture(width, SIDE, TextureFormat::Rgba8UnormSrgb, None);
    image.sampler = ImageSampler::nearest();
    let target = app.world_mut().resource_mut::<Assets<Image>>().add(image);
    let mesh = app
        .world_mut()
        .resource_mut::<Assets<Mesh>>()
        .add(tops(&layers));
    let material = app.world().resource::<ChunkMaterial>().0.clone();
    // The packed vertices give Bevy no bounds to cull by.
    app.world_mut().spawn((
        Mesh3d(mesh),
        MeshMaterial3d(material),
        bevy::camera::visibility::NoFrustumCulling,
    ));
    let middle = Vec3::new(DRAWN.len() as f32 / 2.0, 0.0, 0.5);
    app.world_mut().spawn((
        Camera3d::default(),
        RenderTarget::Image(target.clone().into()),
        Msaa::Off,
        bevy::core_pipeline::tonemapping::Tonemapping::None,
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::Fixed {
                width: DRAWN.len() as f32,
                height: 1.0,
            },
            ..OrthographicProjection::default_3d()
        }),
        Transform::from_translation(middle + Vec3::Y * 10.0).looking_at(middle, Vec3::NEG_Z),
    ));
    // The shaders load on other threads, then the pipelines are made: until something is
    // drawn over the empty background (a uniform picture).
    let drawn = (0..100).any(|_| {
        for _ in 0..5 {
            app.update();
            std::thread::sleep(Duration::from_millis(10));
        }
        let picture = picture(&mut app, &target);
        let texels = picture.as_chunks::<4>().0;
        texels.iter().any(|texel| texel != &texels[0])
    });
    assert!(drawn, "the terrain never shows: {:#?}", state_of(&mut app));

    // To look at when it fails.
    let pictures = std::env::temp_dir().join("mossholm_gpu_tests");
    std::fs::create_dir_all(&pictures).unwrap();
    let mut seen = Vec::new();
    for _ in 0..3 {
        // Held still while the picture is taken.
        app.world_mut()
            .resource_mut::<VideoSettings>()
            .animated_textures = false;
        app.update();
        let picture = picture(&mut app, &target);
        let path = pictures.join(format!("terrain_{}.png", seen.len()));
        image::save_buffer(path, &picture, width, SIDE, image::ColorType::Rgba8).unwrap();
        seen.push([0, 1, 2, 3, 4, 5].map(|x: u32| {
            let name = DRAWN[x as usize];
            frame_shown(name, &square(&picture, x))
                .unwrap_or_else(|| panic!("square {x} shows no frame of {name}"))
        }));
        app.world_mut()
            .resource_mut::<VideoSettings>()
            .animated_textures = true;
        for _ in 0..25 {
            app.update();
        }
    }
    let broken = app
        .sub_app(RenderApp)
        .world()
        .resource::<PipelineCache>()
        .pipelines()
        .filter(|pipeline| matches!(pipeline.state, CachedPipelineState::Err(_)))
        .count();
    assert_eq!(broken, 0, "shader errors, in the log above");

    // 125 ms between two pictures: five frames of 25 ms further on the belt.
    for pair in seen.windows(2) {
        assert_eq!(pair[1][0], (pair[0][0] + 5) % 16, "the belt: {seen:?}");
        assert_ne!(pair[1][1], pair[0][1], "the slow one moves too: {seen:?}");
        assert_eq!(pair[1][2], 0, "a still texture");
    }
    let [.., a, b, c] = seen[0];
    assert!(
        a != b || b != c,
        "scattered blocks are not in step: {seen:?}"
    );
}
