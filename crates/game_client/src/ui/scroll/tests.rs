//! The scrolled column headless: the keyboard's focus brings its whole row into view, a
//! click's does not (the scrolling itself is Bevy's `ScrollIntoView`); and how tall it is.

use bevy::input_focus::tab_navigation::TabIndex;

use super::super::test_support::{add_layout, bounds, focus_on, kit_app, theme};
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

/// A column of 400 px holding a scrolled one of `rows` rows of 50 px, then a button of 60 px;
/// returns where both stand, and whether the bar shows.
fn laid_out(list: bool, rows: usize) -> (Rect, Rect, bool) {
    #[derive(Component)]
    struct Below;

    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_plugins((super::super::theme::plugin, plugin));
    add_layout(&mut app, UVec2::new(1280, 720));
    let theme = theme(&app);
    app.world_mut()
        .commands()
        .spawn(Node {
            width: px(600),
            height: px(400),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            ..default()
        })
        .with_children(|parent| {
            let area = if list {
                spawn_list(parent, Marker, Node::default(), &theme)
            } else {
                spawn_scroll(parent, Marker, &theme)
            };
            for _ in 0..rows {
                parent.commands().spawn((
                    Node {
                        width: px(300),
                        height: px(50),
                        flex_shrink: 0.0,
                        ..default()
                    },
                    ChildOf(area),
                ));
            }
            parent.spawn((
                Node {
                    width: px(100),
                    height: px(60),
                    flex_shrink: 0.0,
                    ..default()
                },
                Below,
            ));
        });
    app.update();
    let world = app.world_mut();
    let area = world
        .query_filtered::<Entity, With<Marker>>()
        .single(world)
        .unwrap();
    let below = world
        .query_filtered::<Entity, With<Below>>()
        .single(world)
        .unwrap();
    let shown = world
        .query_filtered::<&Visibility, With<Scrollbar>>()
        .single(world)
        .is_ok_and(|bar| *bar != Visibility::Hidden);
    (bounds(&app, area), bounds(&app, below), shown)
}

/// A list is as tall as its rows, without a bar, until its column is full: then it takes the
/// room left and scrolls. What follows it is never pushed out.
#[test]
fn a_list_is_no_taller_than_its_rows_nor_than_the_room_left() {
    let (list, below, bar) = laid_out(true, 2);
    assert!((100.0..130.0).contains(&list.height()), "{list:?}");
    assert_eq!(list.center().x, 300.0, "centred, bar or not");
    assert_eq!(below.min.y, list.max.y);
    assert!(!bar);

    let (list, below, bar) = laid_out(true, 30);
    assert_eq!((list.min.y, list.max.y), (0.0, 340.0));
    assert_eq!(below.max.y, 400.0);
    assert!(bar);
}

/// The other column always fills the room left.
#[test]
fn a_scrolled_column_fills_the_room_left() {
    for (rows, shown) in [(2, false), (30, true)] {
        let (column, below, bar) = laid_out(false, rows);
        assert_eq!((column.min.y, column.max.y), (0.0, 340.0), "{rows} rows");
        assert_eq!(below.max.y, 400.0, "{rows} rows");
        assert_eq!(bar, shown, "{rows} rows");
    }
}
