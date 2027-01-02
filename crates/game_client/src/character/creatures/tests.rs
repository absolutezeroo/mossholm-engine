use bevy::mesh::MeshTag;
use game_content::creature_looks::CreatureLook;
use game_protocol::{ActName, CreatureEvent, CreatureState, Looked, MoveInput};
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
        .init_resource::<crate::creatures::Called>()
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
        own: 0,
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

/// A kind whose clips are still being sampled is not drawn, and no frame waits for them; the others are.
#[test]
fn one_whose_clips_are_read_is_awaited() {
    let mut app = app(10);
    let never = AsyncComputeTaskPool::get().spawn(std::future::pending());
    let reading = Kit::Reading(Reading {
        scene: Handle::default(),
        coats: Vec::new().into(),
        clips: never,
    });
    let slow = CreatureName::new("nobody:reads").unwrap();
    let mut shown = app.world_mut().resource_mut::<ShownCreatures>();
    shown.kits.insert(slow.clone(), reading);
    let mut awaited = here(1, 2);
    if let CreatureEvent::Here { kind, .. } = &mut awaited {
        *kind = slow;
    }
    tell(&mut app, vec![awaited, here(2, 4)]);
    app.update();
    assert_eq!(drawn(&mut app), [4.0]);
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
            model: "nobody/assets/models/else.glb".to_owned(),
            plays: Default::default(),
            acts: Default::default(),
            fidgets: Default::default(),
            head: None,
            gives: Default::default(),
            calls: Default::default(),
            steps: Default::default(),
            coats: Vec::new(),
            sizes: (1.0, 1.0),
            glides: None,
            leans: 0.0,
            swarm: None,
            shown: Default::default(),
        }),
    );
    app.update();
    assert_eq!(drawn(&mut app).len(), 0);
    for _ in 0..=EMPTIED_FRAMES {
        app.update();
    }
    assert_eq!(drawn(&mut app).len(), 1);
}

/// What is seen of one draws it by another look, where its look names one; as before for what it does not know.
#[test]
fn what_is_seen_of_one_draws_it_by_another_look() {
    let mut app = app(10);
    tell(&mut app, vec![here(1, 2)]);
    let look = |app: &App| {
        let shown = &app.world().resource::<ShownCreatures>().all[&CreatureId(1)];
        (shown.root, shown.look.as_str().to_owned())
    };
    let kind = look(&app).1;
    let plain = CreatureLook {
        model: "nobody/assets/models/else.glb".to_owned(),
        plays: Default::default(),
        acts: Default::default(),
        fidgets: Default::default(),
        head: None,
        gives: Default::default(),
        calls: Default::default(),
        steps: Default::default(),
        coats: Vec::new(),
        sizes: (1.0, 1.0),
        glides: None,
        leans: 0.0,
        swarm: None,
        shown: [
            ("bare".to_owned(), "t:bare".to_owned()),
            ("lost".to_owned(), "t:gone".to_owned()),
        ]
        .into(),
    };
    let mut looks = app.world_mut().resource_mut::<Looks>();
    looks.0.insert(kind.clone(), Arc::new(plain.clone()));
    looks.0.insert("t:bare".to_owned(), Arc::new(plain));
    for _ in 0..=EMPTIED_FRAMES + 1 {
        app.update();
    }
    let (first, name) = look(&app);
    assert_eq!(name, kind);
    let shows = |what: Option<&str>| CreatureEvent::Shows {
        id: CreatureId(1),
        what: what.and_then(ActName::new),
    };
    tell(&mut app, vec![shows(Some("bare"))]);
    let (second, name) = look(&app);
    assert_eq!(name, "t:bare");
    assert_ne!(first, second);
    // No look says how that is, or it is gone: that of its kind.
    for what in [Some("other"), Some("lost"), None] {
        tell(&mut app, vec![shows(what)]);
        assert_eq!(look(&app).1, kind, "{what:?}");
        assert_eq!(drawn(&mut app).len(), 1);
    }
    let third = look(&app).0;
    tell(&mut app, vec![shows(Some("other"))]);
    assert_eq!(look(&app).0, third, "the same look is not made again");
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

/// Seen from its eyes and from the way it is turned: to its left, then up, never past half a turn.
/// On its way, the head of one that turns goes first, the short way; not of one that stands, that is off the ground, or that is
/// already turned the way it goes.
#[test]
fn a_head_goes_first_in_a_turn() {
    let goes = |x: i32, on_ground: bool| {
        let mut state = PlayerState::default();
        state.vel.x = x;
        state.movement.on_ground = on_ground;
        state
    };
    let eighth = PI / 4.0;
    let to_its_left = leads(&goes(300, true), eighth).unwrap();
    assert!((to_its_left.yaw - eighth).abs() < 1e-5 && to_its_left.pitch == 0.0);
    let round = leads(&goes(300, true), TAU - eighth).unwrap();
    assert!((round.yaw + eighth).abs() < 1e-5);
    assert_eq!(leads(&goes(0, true), eighth), None);
    assert_eq!(leads(&goes(300, false), eighth), None);
    assert_eq!(leads(&goes(300, true), LEADS_FROM / 2.0), None);
}

/// It leans up as it rises and down as it sinks, never on the ground nor more than its look says, and around its middle.
#[test]
fn it_leans_as_it_rises() {
    let state = |across: i32, up: i32, on_ground: bool| {
        let mut state = PlayerState::default();
        (state.vel.x, state.vel.y) = (across, up);
        state.movement.on_ground = on_ground;
        state
    };
    let eighth = std::f32::consts::FRAC_PI_4;
    assert!((leans(&state(300, 300, false), 60.0) - eighth).abs() < 1e-5);
    assert!((leans(&state(300, -300, false), 60.0) + eighth).abs() < 1e-5);
    assert!((leans(&state(300, 300, false), 30.0) - 30.0_f32.to_radians()).abs() < 1e-5);
    assert_eq!(leans(&state(300, 300, false), 0.0), 0.0);
    assert_eq!(leans(&state(300, 300, true), 60.0), 0.0);
    // Straight up, slowly: hardly at all.
    assert!(leans(&state(0, 10, false), 60.0) < 0.2);

    let (feet, middle) = (Vec3::new(3.0, 4.0, 5.0), Vec3::Y * 0.5);
    let place = leaning(feet, middle, (0.7, eighth));
    assert!(place.transform_point(middle).distance(feet + middle) < 1e-5);
    // What is before it is higher than its middle.
    assert!(place.transform_point(middle + Vec3::NEG_Z).y > feet.y + 1.0);
    assert_eq!(leaning(feet, middle, (0.0, 0.0)).translation, feet);
}

#[test]
fn its_head_finds_who_it_looks_at() {
    let quarter = PI / 2.0;
    let ahead = faces(Vec3::NEG_Z * 4.0, 0.0).unwrap();
    assert!(ahead.yaw.abs() < 1e-5 && ahead.pitch.abs() < 1e-5);
    // Turned a quarter to the left, it has what was ahead on its right.
    let right = faces(Vec3::NEG_Z * 4.0, quarter).unwrap();
    assert!((right.yaw + quarter).abs() < 1e-5, "{right:?}");
    let left = faces(Vec3::new(-3.0, 3.0, 0.0), 0.0).unwrap();
    assert!((left.yaw - quarter).abs() < 1e-5, "{left:?}");
    assert!((left.pitch - PI / 4.0).abs() < 1e-5, "{left:?}");
    let round = faces(Vec3::NEG_X, TAU - 0.1).unwrap();
    assert!((round.yaw - quarter - 0.1).abs() < 1e-5, "{round:?}");
    assert_eq!(faces(Vec3::Y, 0.0), None);
}

/// What the server says it does, and whom it looks at, reach the entity that is posed; one that looks at a
/// creature that is gone looks at nothing.
#[test]
fn what_it_does_reaches_its_model() {
    let mut app = app(10);
    let act = ActName::new("graze").unwrap();
    let acts = CreatureEvent::Acts {
        id: CreatureId(1),
        act: Some(act.clone()),
        looks_at: Some(Looked::Creature(CreatureId(2))),
    };
    tell(&mut app, vec![here(1, 2), here(2, 6), acts]);
    app.update();
    let moves = |app: &mut App| {
        let mut all = app.world_mut().query::<(&Transform, &CreatureMoves)>();
        let mut found = all.iter(app.world());
        let one = found.find(|(place, _)| place.translation.x == 2.0).unwrap();
        one.1.clone()
    };
    let now = moves(&mut app);
    assert_eq!(now.act, Some(act));
    // It faces −Z; the other is to its right.
    assert!((now.faces.unwrap().yaw + PI / 2.0).abs() < 1e-3);
    let gone = CreatureEvent::Gone { id: CreatureId(2) };
    tell(&mut app, vec![gone]);
    assert_eq!(moves(&mut app).faces, None);
}
