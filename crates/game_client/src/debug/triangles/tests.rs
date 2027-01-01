//! The walk over the chunks, the panel and the heat map, without a card: the materials and the
//! numbers the entities carry are what the card would read.

use bevy::camera::CameraProjection;
use bevy::diagnostic::DiagnosticsPlugin;

use super::*;
use crate::debug::overlay::OverlayState;
use crate::debug_options::shown::{Shown, When};
use crate::shading::ShadingLook;
use crate::terrain::chunks::{Appearances, Bucket};
use crate::terrain::fall::columns::Drops;
use crate::terrain::light::TerrainLight;
use crate::terrain::material::TerrainExtension;
use crate::terrain::meshing::{MeshQueue, MeshingSettings, SeenAfar};
use crate::terrain::moving::MovingParts;
use game_sim::VoxelWorld;

/// The walk goes round in this many frames.
const FRAMES: u32 = 3;
const HOTTEST: u64 = 1000;

/// The tools, with a camera at the origin that looks north (-Z) and no chunk.
fn app() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, DiagnosticsPlugin))
        .insert_resource(DebugSettings {
            triangle_frames: FRAMES,
            triangle_heat: HOTTEST,
            ..DebugSettings::default()
        })
        .init_resource::<Shown>()
        .init_resource::<OverlayState>()
        .init_resource::<Assets<TerrainMaterial>>()
        .init_resource::<ChunkEntities>()
        .init_resource::<VoxelWorld>()
        .init_resource::<TerrainLight>()
        .init_resource::<Appearances>()
        .init_resource::<Drops>()
        .init_resource::<MovingParts>()
        .init_resource::<SeenAfar>()
        .init_resource::<MeshingSettings>()
        .init_resource::<MeshQueue>()
        .init_resource::<Triangles>()
        .add_systems(Startup, spawn_panel)
        .add_systems(
            Update,
            (
                follow,
                paint,
                walk.run_if(|triangles: Res<'_, Triangles>| triangles.shown || triangles.heat),
                tell.run_if(|triangles: Res<'_, Triangles>| triangles.shown),
            )
                .chain(),
        );
    let eye = GlobalTransform::default();
    let frustum = PerspectiveProjection::default().compute_frustum(&eye);
    app.world_mut().spawn((Camera3d::default(), frustum, eye));
    app.update();
    app
}

fn spawn(
    app: &mut App,
    pos: ChunkPos,
    bucket: Bucket,
    triangles: u64,
    seen: ViewVisibility,
) -> Entity {
    let entity = app.world_mut().spawn((TerrainChunk, seen)).id();
    let size = MeshSize {
        vertices: 2 * triangles,
        triangles,
    };
    app.world_mut().resource_mut::<ChunkEntities>().insert(
        (pos, bucket),
        entity,
        Handle::default(),
        size,
    );
    entity
}

fn ask(app: &mut App, entry: Entry, when: When) {
    app.world_mut().resource_mut::<Shown>().set(entry, when);
    for _ in 0..FRAMES {
        app.update();
    }
}

fn heat(app: &App, entity: Entity) -> Option<MeshTag> {
    app.world().get::<MeshTag>(entity).cloned()
}

/// The chunk ahead is told of, with both its meshes; neither the one behind the camera nor the one
/// no sight line reaches. All three are loaded.
#[test]
fn the_panel_tells_of_the_chunks_in_view() {
    let mut app = app();
    let ahead = ChunkPos::new(0, 0, -3);
    let (shown, hidden) = (ViewVisibility::VISIBLE, ViewVisibility::HIDDEN);
    spawn(&mut app, ahead, Bucket::Opaque, 100, shown);
    spawn(&mut app, ahead, Bucket::Cutout, 40, shown);
    spawn(&mut app, ChunkPos::new(0, 0, 3), Bucket::Opaque, 7, shown);
    spawn(&mut app, ChunkPos::new(0, 0, -5), Bucket::Opaque, 9, hidden);
    for _ in 0..2 * FRAMES {
        app.update();
    }
    assert!(app.world().resource::<Triangles>().report().is_none());

    ask(&mut app, Entry::Triangles, When::Always);
    let triangles = app.world().resource::<Triangles>();
    let report = triangles.report().expect("every slice was taken");
    assert_eq!(report.loaded, 156);
    assert_eq!((report.in_view.chunks, report.in_view.triangles), (1, 140));
    assert_eq!((report.buckets.opaque, report.buckets.cutout), (100, 40));
    assert_eq!(report.counted.chunks, 0, "its neighbours are not there");
    let nearest = &report.rings[0];
    assert_eq!((nearest.to, nearest.drawn.triangles), (Some(4), 140));

    let world = app.world_mut();
    let mut panels = world.query_filtered::<(&Text, &Visibility), With<Panel>>();
    let (text, visibility) = panels.single(world).unwrap();
    assert!(text.0.contains("Triangles in view: 140 in 1 chunks"));
    assert_eq!(visibility, Visibility::Inherited);
    // Told anew at each round, not added to the last one.
    for _ in 0..FRAMES {
        app.update();
    }
    let triangles = app.world().resource::<Triangles>();
    assert_eq!(triangles.report().unwrap().in_view.triangles, 140);

    ask(&mut app, Entry::Triangles, When::Never);
    assert!(app.world().resource::<Triangles>().report().is_none());
    let world = app.world_mut();
    let (_, visibility) = panels.single(world).unwrap();
    assert_eq!(visibility, Visibility::Hidden);
}

/// Every mesh of a chunk has the heat of the whole chunk, in view or not, and the materials show it
/// as long as the map is on.
#[test]
fn the_heat_map_colours_every_chunk_by_all_it_draws() {
    let mut app = app();
    let material = app
        .world_mut()
        .resource_mut::<Assets<TerrainMaterial>>()
        .add(TerrainMaterial {
            base: StandardMaterial::default(),
            extension: TerrainExtension {
                textures: Handle::default(),
                shading: ShadingLook::default(),
                frame_light: Handle::default(),
                tints: Handle::default(),
                drawn_mask: Handle::default(),
                frames: Handle::default(),
                moving_boxes: Handle::default(),
                moving_poses: Handle::default(),
                model_corners: Handle::default(),
                far: false,
                heat: false,
            },
        });
    app.insert_resource(ChunkMaterial(material.clone()));
    let is_hot = |app: &App| {
        let materials = app.world().resource::<Assets<TerrainMaterial>>();
        materials.get(&material).unwrap().extension.heat
    };
    let (shown, hidden) = (ViewVisibility::VISIBLE, ViewVisibility::HIDDEN);
    let heavy = ChunkPos::new(0, 0, -3);
    let cubes = spawn(&mut app, heavy, Bucket::Opaque, HOTTEST - 10, shown);
    let leaves = spawn(&mut app, heavy, Bucket::Cutout, 10, shown);
    let behind = spawn(&mut app, ChunkPos::new(0, 0, 3), Bucket::Opaque, 0, hidden);
    app.update();
    assert!(!is_hot(&app));
    assert!(heat(&app, cubes).is_none());

    ask(&mut app, Entry::TriangleHeat, When::Always);
    assert!(is_hot(&app));
    let tag = |level| Some(MeshTag::new(level));
    assert_eq!(heat(&app, cubes), tag(255));
    assert_eq!(heat(&app, leaves), tag(255));
    assert_eq!(heat(&app, behind), tag(1));
    assert!(app.world().resource::<Triangles>().report().is_none());

    ask(&mut app, Entry::TriangleHeat, When::Never);
    assert!(!is_hot(&app));
}

#[test]
fn heat_goes_from_the_first_step_to_the_last() {
    assert_eq!(heat_level(0, HOTTEST), 1);
    assert_eq!(heat_level(HOTTEST / 2, HOTTEST), 128);
    assert_eq!(heat_level(HOTTEST, HOTTEST), 255);
    assert_eq!(heat_level(u64::MAX, HOTTEST), 255);
    assert_eq!(heat_level(5, 0), 255, "a setting of nothing");
}
