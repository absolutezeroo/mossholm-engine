//! What breathes, on a clock of the test's: a hundred milliseconds a frame.

use std::time::Duration;

use bevy::time::TimeUpdateStrategy;

use super::*;

/// How many nodes were written since the last frame.
#[derive(Resource, Default)]
struct Written(usize);

fn app() -> App {
    let mut app = App::new();
    let step = Duration::from_millis(100);
    app.add_plugins((
        MinimalPlugins,
        crate::schedule::plugin,
        crate::ui::appear::plugin,
        super::plugin,
    ))
    .init_resource::<InterfaceSettings>()
    .init_resource::<Written>()
    .insert_resource(TimeUpdateStrategy::ManualDuration(step))
    .add_systems(
        Last,
        |nodes: Query<'_, '_, (), Changed<Node>>, mut written: ResMut<'_, Written>| {
            written.0 = nodes.iter().count();
        },
    );
    app.world_mut().spawn((Window::default(), PrimaryWindow));
    app.update();
    app
}

fn colour(alpha: f32) -> Color {
    Color::srgba(1.0, 0.8, 0.5, alpha)
}

/// A box of every paint, that goes down to half in a second and is back after another.
fn spawn(app: &mut App) -> Entity {
    let stops = vec![ColorStop::auto(colour(0.8)), ColorStop::auto(colour(0.0))];
    let said = Breathing {
        ms: 2_000,
        least: 50,
    };
    let entity = app
        .world_mut()
        .spawn((
            Node::default(),
            BackgroundColor(colour(1.0)),
            BorderColor::all(colour(0.4)),
            BackgroundGradient(vec![Gradient::Radial(RadialGradient {
                stops,
                ..default()
            })]),
            BoxShadow::new(colour(0.6), px(0), px(4), px(0), px(8)),
            ImageNode::solid_color(colour(0.2)),
            Breathes::new(said),
        ))
        .id();
    app.update();
    entity
}

/// The opacity of each paint: the box, its border, its gradient's first colour, its shadow, its picture.
fn opacity(app: &App, entity: Entity) -> [f32; 5] {
    let world = app.world();
    let Gradient::Radial(gradient) = &world.get::<BackgroundGradient>(entity).unwrap().0[0] else {
        panic!("another gradient");
    };
    [
        world.get::<BackgroundColor>(entity).unwrap().0,
        world.get::<BorderColor>(entity).unwrap().left,
        gradient.stops[0].color,
        world.get::<BoxShadow>(entity).unwrap().0[0].color,
        world.get::<ImageNode>(entity).unwrap().color,
    ]
    .map(|color| color.alpha())
}

const WHOLE: [f32; 5] = [1.0, 0.4, 0.8, 0.6, 0.2];

fn assert_left(app: &App, entity: Entity, left: f32) {
    for (now, whole) in opacity(app, entity).into_iter().zip(WHOLE) {
        assert!(
            (now - whole * left).abs() < 1e-3,
            "{now} of {whole}, not {left}"
        );
    }
}

fn wait(app: &mut App, frames: usize) {
    for _ in 0..frames {
        app.update();
    }
}

#[test]
fn all_it_is_painted_with_goes_down_and_comes_back() {
    let mut app = app();
    let entity = spawn(&mut app);
    assert_left(&app, entity, 1.0);
    for _ in 0..3 {
        wait(&mut app, 5);
        assert_left(&app, entity, 0.75);
        assert_eq!(app.world().resource::<Written>().0, 0, "nothing laid out");
        wait(&mut app, 5);
        assert_left(&app, entity, 0.5);
        wait(&mut app, 10);
        assert_left(&app, entity, 1.0);
    }
}

#[test]
fn it_is_whole_with_less_motion_and_in_a_window_not_in_use() {
    let mut app = app();
    let entity = spawn(&mut app);
    let less = |app: &mut App, less: bool| {
        app.world_mut()
            .resource_mut::<InterfaceSettings>()
            .less_motion = less;
    };
    let used = |app: &mut App, used: bool| {
        let world = app.world_mut();
        let mut windows = world.query::<&mut Window>();
        windows.single_mut(world).unwrap().focused = used;
    };
    wait(&mut app, 10);
    assert_left(&app, entity, 0.5);
    less(&mut app, true);
    wait(&mut app, 1);
    assert_left(&app, entity, 1.0);
    wait(&mut app, 10);
    assert_left(&app, entity, 1.0);
    less(&mut app, false);
    wait(&mut app, 10);
    assert_left(&app, entity, 0.5);
    used(&mut app, false);
    wait(&mut app, 7);
    assert_left(&app, entity, 1.0);
    used(&mut app, true);
    wait(&mut app, 5);
    assert_left(&app, entity, 0.75);
}
