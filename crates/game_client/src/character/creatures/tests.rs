use bevy::mesh::MeshTag;
use game_content::creature_looks::CreatureLook;
use game_protocol::{CreatureEvent, CreatureState, MoveInput};
use game_sim::{Blocks, VoxelWorld};
use game_voxel::{SUB_BLOCK_UNITS, SubBlockPos};

use super::super::animation::AnimationSettings;
use super::super::material::CharacterMaterials;
use super::*;
use crate::net::CreaturesTold;
use crate::shading::ShadingSettings;

const U: i32 = SUB_BLOCK_UNITS;

/// A camera at the origin, and nothing loaded from the disk: every creature is a box.
fn app(most: usize) -> App {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .init_resource::<Assets<Mesh>>()
        .init_resource::<Assets<StandardMaterial>>()
        .init_resource::<Assets<CharacterMaterial>>()
        .init_resource::<CharacterMaterials>()
        .init_resource::<ShadingSettings>()
        .init_resource::<AnimationSettings>()
        .init_resource::<Bodies>()
        .init_resource::<VoxelWorld>()
        .init_resource::<CreaturesTold>()
        .init_resource::<Creatures>()
        .init_resource::<Looks>()
        .insert_resource(CreatureSettings {
            distance: 50.0,
            most,
            ..CreatureSettings::default()
        })
        .insert_resource(Blocks(game_content::test_support::shipped_registry()))
        .add_systems(Update, crate::creatures::follow);
    plugin(&mut app);
    super::super::light::plugin(&mut app);
    let world = app.world_mut();
    world.spawn((Camera3d::default(), GlobalTransform::default()));
    for _ in 0..=EMPTIED_FRAMES {
        app.update();
    }
    app
}

fn here(id: u32, x: i32) -> CreatureEvent {
    CreatureEvent::Here {
        id: CreatureId(id),
        kind: CreatureName::new("nobody:knows").unwrap(),
        body: 0,
        state: CreatureState {
            pos: SubBlockPos::new(x * U, 0, 0),
            ..CreatureState::default()
        },
        input: MoveInput::default(),
    }
}

fn tell(app: &mut App, events: Vec<CreatureEvent>) {
    app.world_mut().resource_mut::<CreaturesTold>().0 = events;
    app.update();
}

/// Where the creatures are drawn, in blocks to the right of the camera.
fn drawn(app: &mut App) -> Vec<f32> {
    let mut roots = app
        .world_mut()
        .query_filtered::<&Transform, With<CreatureInWorld>>();
    let mut drawn: Vec<_> = roots
        .iter(app.world())
        .map(|place| place.translation.x)
        .collect();
    drawn.sort_by(f32::total_cmp);
    drawn
}

/// The nearest are drawn, no more than asked for, and each goes when the server says so.
#[test]
fn the_nearest_are_drawn_until_they_go() {
    let mut app = app(3);
    let told = [(40, 40), (10, 10), (60, 60), (30, 30), (20, 20)];
    tell(&mut app, told.map(|(id, x)| here(id, x)).into());
    assert_eq!(drawn(&mut app), [10.0, 20.0, 30.0]);
    let gone = CreatureEvent::Gone { id: CreatureId(10) };
    tell(&mut app, vec![gone]);
    assert_eq!(drawn(&mut app), [20.0, 30.0, 40.0]);
    let far = [20, 30, 40].map(|id| CreatureEvent::Gone { id: CreatureId(id) });
    tell(&mut app, far.into());
    assert_eq!(drawn(&mut app), [0.0; 0], "the last is too far");
}

/// Many that come at once are made over several frames.
#[test]
fn many_are_made_over_several_frames() {
    let mut app = app(100);
    let many = (0..20).map(|id| here(id, 1)).collect();
    tell(&mut app, many);
    assert_eq!(drawn(&mut app).len(), IN_A_FRAME);
    app.update();
    app.update();
    assert_eq!(drawn(&mut app).len(), 20);
}

/// One without a look is a box of its body's size, standing on its feet, lit.
#[test]
fn one_without_a_look_is_a_box() {
    let mut app = app(10);
    tell(&mut app, vec![here(1, 2), here(2, 4)]);
    let mut boxes = app
        .world_mut()
        .query::<(&Mesh3d, &MeshMaterial3d<CharacterMaterial>, Has<MeshTag>)>();
    let boxes: Vec<_> = boxes
        .iter(app.world())
        .map(|(mesh, material, tag)| (mesh.0.clone(), material.0.clone(), tag))
        .collect();
    assert_eq!(boxes.len(), 2);
    assert_eq!(boxes[0], boxes[1], "one mesh and one material for the kind");
    assert!(boxes[0].2);
    let body = *app.world().resource::<Bodies>().motion(None);
    let mesh = app.world().resource::<Assets<Mesh>>().get(&boxes[0].0);
    let positions = mesh.unwrap().attribute(Mesh::ATTRIBUTE_POSITION).unwrap();
    let positions = positions.as_float3().unwrap();
    let heights = positions.iter().map(|[_, y, _]| *y);
    let (low, high) = heights.fold((f32::MAX, f32::MIN), |(low, high), y| {
        (low.min(y), high.max(y))
    });
    assert!(low.abs() < 1e-5 && (high - to_blocks_f32(body.height)).abs() < 1e-5);
}

/// Other files: what was made from the old ones goes, and comes back from the new ones.
#[test]
fn new_looks_make_them_again() {
    let mut app = app(10);
    tell(&mut app, vec![here(1, 2)]);
    assert_eq!(drawn(&mut app).len(), 1);
    app.world_mut().resource_mut::<Looks>().0.insert(
        "nobody:else".to_owned(),
        Arc::new(CreatureLook {
            pack: "nobody".to_owned(),
            model: "models/else.glb".to_owned(),
            plays: Default::default(),
        }),
    );
    app.update();
    assert_eq!(drawn(&mut app).len(), 0);
    for _ in 0..=EMPTIED_FRAMES {
        app.update();
    }
    assert_eq!(drawn(&mut app).len(), 1);
}

#[test]
fn it_turns_the_short_way() {
    let quarter = PI / 2.0;
    let half = turn(0.1, TAU - 0.1, 0.5);
    assert!(half.sin().abs() < 1e-5 && half.cos() > 0.0, "{half}");
    assert!((turn(0.0, quarter, 1.0) - quarter).abs() < 1e-5);
    let back = turn(TAU - 0.1, 0.1, 1.0);
    assert!((back - 0.1).abs() < 1e-5, "{back}");
}
