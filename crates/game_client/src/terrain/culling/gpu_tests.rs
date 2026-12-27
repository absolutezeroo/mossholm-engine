//! What is blended, culled on the CPU for real: the picture is the one of meshes the card alone
//! culls, in the very frame the camera turns to them, and the list Bevy sorts holds only what is in
//! view. Ignored by default (it needs a GPU):
//!
//! ```sh
//! cargo nextest run --workspace --run-ignored only -E "test(gpu_tests)"
//! ```

use bevy::camera::RenderTarget;
use bevy::core_pipeline::core_3d::Transparent3d;
use bevy::prelude::*;
use bevy::render::render_phase::ViewSortedRenderPhases;
use bevy::render::render_resource::TextureFormat;
use bevy::render::{RenderApp, RenderPlugin, pipelined_rendering::PipelinedRenderingPlugin};
use bevy::window::ExitCondition;
use bevy::winit::WinitPlugin;

use super::NoCpuCulling;
use crate::terrain::facing::gpu_tests::shot;

/// Panes all around the camera, in rings.
const PANES: usize = 96;

/// The picture and the length of the sorted list, in the first frame after each turn.
fn turns(cpu_culled: bool) -> Vec<(Vec<u8>, usize)> {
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
    );
    app.finish();
    app.cleanup();
    let world = app.world_mut();
    let image = Image::new_target_texture(320, 180, TextureFormat::Rgba8UnormSrgb, None);
    let target = world.resource_mut::<Assets<Image>>().add(image);
    for at in 0..PANES {
        // A mesh of its own, as each chunk has. Neighbours of the sorted list that share one are one
        // draw, and the card that culls numbers its instances in the order its threads end
        // (`mesh_preprocess.wesl`): they are then blended in any order.
        let pane = world
            .resource_mut::<Assets<Mesh>>()
            .add(Cuboid::new(3.0, 3.0, 0.2));
        let hue = at as f32 * 47.0 % 360.0;
        let material = world
            .resource_mut::<Assets<StandardMaterial>>()
            .add(StandardMaterial {
                base_color: Color::hsla(hue, 0.9, 0.5, 0.5),
                alpha_mode: AlphaMode::Blend,
                unlit: true,
                ..default()
            });
        let turn = Quat::from_rotation_y(at as f32 * std::f32::consts::TAU / 24.0);
        let away = 8.0 + 4.0 * (at / 24) as f32;
        let mut entity = world.spawn((
            Mesh3d(pane),
            MeshMaterial3d(material),
            Transform::from_translation(turn * Vec3::NEG_Z * away).with_rotation(turn),
        ));
        if !cpu_culled {
            entity.insert(NoCpuCulling);
        }
    }
    let camera = world
        .spawn((
            Camera3d::default(),
            RenderTarget::Image(target.clone().into()),
            Msaa::Off,
            bevy::core_pipeline::tonemapping::Tonemapping::None,
            Transform::default(),
        ))
        .id();
    // The pipelines are made.
    for _ in 0..30 {
        app.update();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    [0.0_f32, 0.3, 2.0, 3.1, 4.5, 0.0]
        .map(|heading| {
            *app.world_mut().get_mut::<Transform>(camera).unwrap() =
                Transform::from_rotation(Quat::from_rotation_y(heading));
            let picture = shot(&mut app, &target);
            let listed = app
                .sub_app(RenderApp)
                .world()
                .resource::<ViewSortedRenderPhases<Transparent3d>>()
                .values()
                .map(|phase| phase.items.len())
                .sum();
            (picture, listed)
        })
        .into()
}

#[test]
#[ignore = "needs a GPU"]
fn what_is_blended_and_out_of_view_is_not_listed_and_the_picture_is_the_same() {
    let (all, culled) = (turns(false), turns(true));
    for (at, ((all, listed), (fewer, kept))) in all.iter().zip(&culled).enumerate() {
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
        assert_eq!(differing, 0, "{differing} texels differ, turn {at}");
        assert_eq!(*listed, PANES, "the card alone culls: all are listed");
        assert!((1..PANES / 2).contains(kept), "{kept} listed, turn {at}");
    }
}
