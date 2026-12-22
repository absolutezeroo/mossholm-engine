//! The scrolled column headless: the keyboard's focus brings its whole row into view, a
//! click's does not. The scrolling itself is Bevy's `ScrollIntoView`.

use bevy::input_focus::tab_navigation::TabIndex;

use super::super::test_support::{focus_on, kit_app, theme};
use super::*;

#[derive(Resource, Default)]
struct Asked(Vec<Entity>);

#[derive(Component)]
struct Marker;

#[test]
fn the_keyboards_focus_brings_its_row_into_view() {
    let mut app = kit_app();
    app.init_resource::<Asked>().add_observer(
        |ask: On<'_, '_, ScrollIntoView>, mut asked: ResMut<'_, Asked>| {
            asked.0.push(ask.original_event_target());
        },
    );
    let theme = theme(&app);
    app.world_mut()
        .commands()
        .spawn(Node::default())
        .with_children(|parent| {
            spawn_scroll(parent, Marker, &theme);
        });
    app.update();
    let world = app.world_mut();
    let area = world
        .query_filtered::<Entity, With<Marker>>()
        .single(world)
        .unwrap();
    let row = world.spawn((Node::default(), UiRow, ChildOf(area))).id();
    let widget = world
        .spawn((Node::default(), TabIndex(0), ChildOf(row)))
        .id();
    let outside = world.spawn((Node::default(), TabIndex(0))).id();

    focus_on(&mut app, widget);
    assert!(app.world().resource::<Asked>().0.is_empty(), "a click");
    app.world_mut().resource_mut::<InputFocusVisible>().0 = true;
    focus_on(&mut app, outside);
    assert!(app.world().resource::<Asked>().0.is_empty(), "not in it");
    focus_on(&mut app, widget);
    let asked = &app.world().resource::<Asked>().0;
    assert!(!asked.is_empty() && asked.iter().all(|entity| *entity == row));
}
