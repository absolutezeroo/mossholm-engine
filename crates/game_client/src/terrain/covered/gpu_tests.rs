//! What is skipped behind a wall, drawn for real: the picture is the one of a camera that skips
//! nothing, also in the very frame something comes out, and with what is blended written by one job
//! (`super::super::blended_jobs`) or by one a mesh. Ignored by default (it needs a GPU):
//!
//! ```sh
//! cargo nextest run --workspace --run-ignored only -E "test(gpu_tests)"
//! ```

use std::sync::{Arc, Mutex};
use std::time::Duration;

use bevy::camera::RenderTarget;
use bevy::diagnostic::DiagnosticsStore;
use bevy::prelude::*;
use bevy::render::RenderPlugin;
use bevy::render::diagnostic::RenderDiagnosticsPlugin;
use bevy::render::pipelined_rendering::PipelinedRenderingPlugin;
use bevy::render::render_resource::TextureFormat;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use bevy::window::ExitCondition;
use bevy::winit::WinitPlugin;

use crate::video_options::VideoSettings;

/// Along the wall, from its middle to past its end, then back.
const WALK: [f32; 8] = [0.0, 6.0, 12.0, 18.0, 24.0, 40.0, 14.0, 0.0];

/// A wall 40 blocks long, a row of balls behind it that goes on past its ends, and panes of glass
/// of every size before and behind it, each a mesh of its own.
fn scene(skip_covered: bool) -> (App, Entity, Handle<Image>) {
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
        super::super::culling::plugin,
        super::plugin,
    ))
    .insert_resource(VideoSettings {
        skip_covered,
        ..default()
    });
    if skip_covered {
        app.add_plugins(super::super::blended_jobs::plugin);
    }
    app.finish();
    app.cleanup();
    let world = app.world_mut();
    let image = Image::new_target_texture(640, 360, TextureFormat::Rgba8UnormSrgb, None);
    let target = world.resource_mut::<Assets<Image>>().add(image);
    let mut meshes = world.resource_mut::<Assets<Mesh>>();
    let wall = meshes.add(Cuboid::new(40.0, 30.0, 1.0));
    let ball = meshes.add(Sphere::new(1.5).mesh().ico(20).unwrap());
    let panes: Vec<Handle<Mesh>> = (0..80)
        .map(|i| meshes.add(Rectangle::new(2.0 + i as f32 * 0.05, 6.0)))
        .collect();
    let mut materials = world.resource_mut::<Assets<StandardMaterial>>();
    let mut painted = |color: Color| {
        materials.add(StandardMaterial {
            base_color: color,
            unlit: true,
            ..default()
        })
    };
    let (grey, red) = (
        painted(Color::srgb(0.5, 0.5, 0.5)),
        painted(Color::srgb(0.9, 0.2, 0.1)),
    );
    let glass = materials.add(StandardMaterial {
        base_color: Color::srgba(0.1, 0.4, 0.9, 0.3),
        alpha_mode: AlphaMode::Blend,
        unlit: true,
        ..default()
    });
    world.spawn((Mesh3d(wall), MeshMaterial3d(grey)));
    for (i, pane) in panes.into_iter().enumerate() {
        let (x, z) = (i as f32 - 40.0, 1.0 + (i % 7) as f32);
        world.spawn((
            Mesh3d(pane),
            MeshMaterial3d(glass.clone()),
            Transform::from_xyz(x, 0.0, if i % 2 == 0 { z } else { -4.0 - z }),
        ));
    }
    for x in -20..=20 {
        world.spawn((
            Mesh3d(ball.clone()),
            MeshMaterial3d(red.clone()),
            Transform::from_xyz(x as f32 * 4.0, 0.0, -10.0),
        ));
    }
    let camera = world
        .spawn((
            Camera3d::default(),
            RenderTarget::Image(target.clone().into()),
            Msaa::Off,
            bevy::core_pipeline::tonemapping::Tonemapping::None,
            Transform::from_xyz(0.0, 0.0, 12.0),
        ))
        .id();
    (app, camera, target)
}

/// The next frame drawn.
fn shot(app: &mut App, target: &Handle<Image>) -> Vec<u8> {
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

/// The pictures of the walk, each of the first frame from its place, and the vertices of a frame
/// of its start, where the card counts them.
fn walk(skip_covered: bool) -> (Vec<Vec<u8>>, Option<f64>) {
    let (mut app, camera, target) = scene(skip_covered);
    // The pipelines are made, then the counts come back a few frames late.
    for _ in 0..60 {
        app.update();
        std::thread::sleep(Duration::from_millis(10));
    }
    let store = app.world().resource::<DiagnosticsStore>();
    let counts: Vec<f64> = store
        .iter()
        .filter(|diagnostic| {
            let path = diagnostic.path().as_str();
            path.contains("opaque_pass") && path.ends_with("/vertex_shader_invocations")
        })
        .filter_map(|diagnostic| Some(diagnostic.measurement()?.value))
        .collect();
    let vertices = (!counts.is_empty()).then(|| counts.iter().sum());
    let pictures = WALK.map(|x| {
        app.world_mut()
            .get_mut::<Transform>(camera)
            .unwrap()
            .translation
            .x = x;
        shot(&mut app, &target)
    });
    (pictures.into(), vertices)
}

#[test]
#[ignore = "needs a GPU"]
fn what_a_wall_hides_is_skipped_and_nothing_of_the_picture_changes() {
    let (all, all_vertices) = walk(false);
    let (skipped, fewer_vertices) = walk(true);
    for (at, (all, skipped)) in WALK.iter().zip(all.iter().zip(&skipped)) {
        let texels = all.as_chunks::<4>().0;
        assert!(
            texels.iter().any(|texel| texel != &texels[0]),
            "nothing drawn"
        );
        let differing = texels
            .iter()
            .zip(skipped.as_chunks::<4>().0)
            .filter(|(a, b)| a != b)
            .count();
        assert_eq!(
            differing, 0,
            "{differing} texels differ, {at} blocks along the wall"
        );
    }
    assert_ne!(all[0], all[5], "the balls show past the wall's end");
    if let (Some(all), Some(fewer)) = (all_vertices, fewer_vertices) {
        assert!(
            fewer < all / 2.0,
            "{fewer} vertices of {all}: nothing skipped"
        );
    }
}
