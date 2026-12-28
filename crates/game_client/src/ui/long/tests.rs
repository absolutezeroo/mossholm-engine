//! A long list of plain rows, laid out by Bevy: nothing empty in sight, nothing that jumps, no row that becomes
//! another's, and the keyboard through all of it.

use std::collections::HashMap;

use bevy::input::InputPlugin;
use bevy::input_focus::{InputDispatchPlugin, InputFocusPlugin};
use bevy::ui_widgets::ScrollAreaPlugin;
use bevy::window::PrimaryWindow;

use super::super::focus::UiRow;
use super::super::scroll::spawn_scroll;
use super::super::test_support::{add_layout, bounds, focused, tap, theme};
use super::*;

const SIGHT: f32 = 400.0;

/// What the rows are made from: how high each is, by its id.
#[derive(Resource)]
struct Heights(Vec<f32>);

/// The button of each row ever seen: never another's.
#[derive(Resource, Default)]
struct Seen(HashMap<Entity, String>);

#[derive(Component)]
struct Column;

#[derive(Component)]
struct Frame;

/// Heights without order, of 40 to 160.
fn uneven(count: usize) -> Vec<f32> {
    (0..count)
        .map(|row| 40.0 + f32::from(u16::try_from(row * 7919 % 121).unwrap()))
        .collect()
}

/// As a menu does: some rows are of two nodes, some of none.
fn build(
    lists: Query<'_, '_, (Entity, &LongList)>,
    heights: Res<'_, Heights>,
    mut commands: Commands<'_, '_>,
) {
    for (list, long) in &lists {
        let mut built = Vec::new();
        for row in long.asked() {
            let mut holder = commands.spawn(Node::default());
            let high = heights.0[row];
            let nodes: &[f32] = match row % 11 {
                3 => &[],
                5 => &[high / 2.0, high / 2.0],
                _ => &[high],
            };
            for (part, height) in nodes.iter().enumerate() {
                let node = Node {
                    width: percent(100),
                    height: px(*height),
                    flex_shrink: 0.0,
                    ..default()
                };
                let button = Node {
                    width: px(50),
                    height: px(20),
                    ..default()
                };
                holder.with_children(|nodes| {
                    let mut node = nodes.spawn((node, UiRow, RowOf(row.to_string())));
                    if part == 0 {
                        let name = format!("play:{row}");
                        node.with_child((button, UiButton { name }, TabIndex(0)));
                    }
                });
            }
            built.push((row, holder.id()));
        }
        if !built.is_empty() {
            commands.queue(move |world: &mut World| take(world, list, built));
        }
    }
}

fn keys(count: usize) -> Arc<[RowKey]> {
    let key = |row: usize| RowKey {
        id: Arc::from(row.to_string()),
        stamp: 0,
    };
    (0..count).map(key).collect()
}

/// A column of 400 pixels over a list of `heights`.
fn list_app(heights: Vec<f32>) -> App {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_plugins((InputPlugin, InputFocusPlugin, InputDispatchPlugin))
        .add_plugins((ScrollAreaPlugin, crate::schedule::plugin))
        .add_plugins((super::super::theme::plugin, super::super::scroll::plugin))
        .add_plugins((super::super::focus::plugin, recall::plugin, plugin))
        .init_resource::<Seen>()
        .add_systems(Update, build.in_set(LongLists::Build));
    add_layout(&mut app, UVec2::new(1280, 720));
    app.world_mut().spawn((Window::default(), PrimaryWindow));
    let theme = theme(&app);
    let keys = keys(heights.len());
    app.insert_resource(Heights(heights));
    app.world_mut()
        .commands()
        .spawn((
            Frame,
            Node {
                width: px(600),
                height: px(SIGHT),
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ))
        .with_children(|frame| {
            let column = spawn_scroll(frame, Column, &theme);
            let list = Node {
                width: percent(100),
                flex_direction: FlexDirection::Column,
                row_gap: px(7),
                flex_shrink: 0.0,
                ..default()
            };
            let long = LongList::new("test", keys, true);
            frame.commands().spawn((list, long, ChildOf(column)));
        });
    for _ in 0..4 {
        next(&mut app);
    }
    app
}

fn column(app: &mut App) -> Entity {
    let world = app.world_mut();
    let mut columns = world.query_filtered::<Entity, With<Column>>();
    columns.single(world).unwrap()
}

fn scroll(app: &mut App, change: impl FnOnce(f32) -> f32) {
    let column = column(app);
    let mut at = app.world_mut().get_mut::<ScrollPosition>(column).unwrap();
    at.0.y = change(at.0.y).max(0.0);
}

/// The rows in the flow, by number, each where its button's row begins.
fn places(app: &mut App) -> HashMap<usize, f32> {
    let world = app.world_mut();
    let mut buttons = world.query::<(Entity, &UiButton, &ChildOf)>();
    let found: Vec<(usize, Entity)> = buttons
        .iter(world)
        .filter(|(_, _, row)| {
            let of = world.get::<ChildOf>(row.parent()).unwrap().parent();
            world.get::<Apart>(of).is_none()
        })
        .map(|(_, button, row)| (button.name["play:".len()..].parse().unwrap(), row.parent()))
        .collect();
    let app: &App = app;
    found
        .into_iter()
        .map(|(row, node)| (row, bounds(app, node).min.y))
        .collect()
}

/// A frame, after which nothing empty is in sight, not too much is built, and every button is still of its item.
fn next(app: &mut App) {
    app.update();
    let column = column(app);
    let sight = bounds(app, column);
    let world = app.world_mut();
    let gaps: Vec<Entity> = world
        .query_filtered::<Entity, With<Gap>>()
        .iter(world)
        .collect();
    let buttons: Vec<(Entity, String)> = world
        .query::<(Entity, &UiButton)>()
        .iter(world)
        .map(|(entity, button)| (entity, button.name.clone()))
        .collect();
    assert!(buttons.len() <= 128, "{} rows", buttons.len());
    for gap in gaps {
        let seen = bounds(app, gap).intersect(sight);
        assert!(seen.height() <= 1.5, "empty in sight: {seen:?}");
    }
    let mut seen = app.world_mut().resource_mut::<Seen>();
    for (entity, name) in buttons {
        let first = seen.0.entry(entity).or_insert_with(|| name.clone());
        assert_eq!(*first, name, "a row became another's");
    }
}

/// Scrolls by `step` for `frames`: each row in sight goes by as much each frame, whatever is measured meanwhile.
fn glide(app: &mut App, step: f32, frames: usize) {
    for frame in 0..frames {
        let before = places(app);
        scroll(app, |at| at + step);
        next(app);
        let after = places(app);
        for (row, was) in before {
            if (0.0..SIGHT).contains(&was)
                && let Some(is) = after.get(&row)
            {
                assert!((was - step - is).abs() <= 1.5, "{frame}: {row}: {was} {is}");
            }
        }
    }
}

#[test]
fn nothing_empty_nor_jumping_while_it_is_scrolled() {
    let mut app = list_app(uneven(1_000));
    glide(&mut app, 60.0, 60);
    glide(&mut app, -40.0, 30);
    // A jump of the bar, then up over rows never seen.
    for to in [40_000.0, 71_234.0, 9_876.0] {
        scroll(&mut app, |_| to);
        next(&mut app);
        next(&mut app);
        glide(&mut app, -50.0, 60);
        glide(&mut app, 50.0, 20);
    }
    // Past the end, and back at the top.
    scroll(&mut app, |_| 1e7);
    for _ in 0..4 {
        next(&mut app);
    }
    assert!(places(&mut app).contains_key(&998));
    scroll(&mut app, |_| 0.0);
    next(&mut app);
    assert!(places(&mut app)[&0] >= 0.0);
}

#[test]
fn as_much_is_built_for_any_number_and_nothing_at_rest() {
    let built = |count: usize| {
        let mut app = list_app(vec![70.0; count]);
        for _ in 0..4 {
            next(&mut app);
        }
        let entities = app.world().entities().count_spawned();
        let column = column(&mut app);
        let list = app.world().get::<Children>(column).unwrap()[0];
        let world = app.world();
        let changed = |world: &World| {
            let scrolled = world.entity(column).get_ref::<ScrollPosition>().unwrap();
            let children = world.entity(list).get_ref::<Children>().unwrap();
            (scrolled.last_changed(), children.last_changed())
        };
        let before = changed(world);
        next(&mut app);
        next(&mut app);
        assert_eq!(changed(app.world()), before, "{count}");
        assert_eq!(app.world().entities().count_spawned(), entities);
        entities
    };
    let few = built(100);
    assert_eq!((built(1_000), built(10_000)), (few, few));
}

fn on(app: &App) -> usize {
    let button = app.world().get::<UiButton>(focused(app).unwrap()).unwrap();
    button.name["play:".len()..].parse().unwrap()
}

/// Whether the row with the focus is whole in the column.
fn is_seen(app: &mut App) -> bool {
    let column = column(app);
    let row = app
        .world()
        .get::<ChildOf>(focused(app).unwrap())
        .unwrap()
        .parent();
    let (sight, row) = (bounds(app, column), bounds(app, row));
    row.min.y >= sight.min.y - 1.5 && row.max.y <= sight.max.y + 1.5
}

fn focus_first(app: &mut App) {
    let world = app.world_mut();
    let mut buttons = world.query::<(Entity, &UiButton)>();
    let first = buttons
        .iter(world)
        .find(|(_, button)| button.name == "play:0")
        .unwrap()
        .0;
    super::focus(world, first);
    next(app);
}

/// Rows of no node, which have nothing to focus, are gone over.
fn after(row: usize) -> usize {
    if row % 11 == 3 { row + 1 } else { row }
}

#[test]
fn the_keyboard_goes_through_every_row() {
    let mut app = list_app(uneven(300));
    focus_first(&mut app);
    let mut row = 0;
    while row < 299 {
        tap(&mut app, KeyCode::ArrowDown);
        next(&mut app);
        row = after(row + 1);
        assert_eq!(on(&app), row);
        assert!(is_seen(&mut app), "{row}");
    }
    tap(&mut app, KeyCode::ArrowDown);
    assert_eq!(on(&app), 299, "the last one");
    let mut last = 299;
    while on(&app) > 0 {
        tap(&mut app, KeyCode::ArrowUp);
        next(&mut app);
        assert!((1..=2).contains(&(last - on(&app))));
        last = on(&app);
        assert!(is_seen(&mut app), "{last}");
    }
}

#[test]
fn home_end_and_pages() {
    let mut app = list_app(uneven(1_000));
    focus_first(&mut app);
    tap(&mut app, KeyCode::End);
    next(&mut app);
    assert_eq!(on(&app), 999);
    assert!(is_seen(&mut app));
    tap(&mut app, KeyCode::PageUp);
    next(&mut app);
    let up = on(&app);
    assert!((990..999).contains(&up), "{up}");
    assert!(is_seen(&mut app));
    tap(&mut app, KeyCode::Home);
    next(&mut app);
    assert_eq!(on(&app), 0);
    assert!(is_seen(&mut app));
    let mut last = 0;
    for _ in 0..30 {
        tap(&mut app, KeyCode::PageDown);
        next(&mut app);
        assert!((1..=12).contains(&(on(&app) - last)), "{last} {}", on(&app));
        last = on(&app);
        assert!(is_seen(&mut app), "{last}");
    }
}

/// Several presses in one frame, from the top of the list: each counts.
#[test]
fn quick_presses_all_count() {
    let mut app = list_app(vec![60.0; 500]);
    focus_first(&mut app);
    for _ in 0..12 {
        step(app.world_mut(), KeyCode::ArrowDown);
    }
    next(&mut app);
    assert_eq!(on(&app), 12);
    step(app.world_mut(), KeyCode::End);
    step(app.world_mut(), KeyCode::ArrowUp);
    next(&mut app);
    next(&mut app);
    // The row before the last is of no node.
    assert_eq!(on(&app), 497);
    assert!(is_seen(&mut app));
}

/// The wheel leaves the focus where it is, far from what is in sight; the next key starts from there.
#[test]
fn the_focus_waits_out_of_sight() {
    let mut app = list_app(uneven(1_000));
    focus_first(&mut app);
    for _ in 0..4 {
        tap(&mut app, KeyCode::PageDown);
    }
    let row = on(&app);
    let widget = focused(&app);
    scroll(&mut app, |_| 60_000.0);
    for _ in 0..5 {
        next(&mut app);
    }
    assert_eq!(focused(&app), widget, "the same widget");
    assert!(!is_seen(&mut app));
    tap(&mut app, KeyCode::ArrowDown);
    next(&mut app);
    assert_eq!(on(&app), after(row + 1));
    assert!(is_seen(&mut app));
}

#[test]
fn an_item_is_reached_by_its_id() {
    let mut app = list_app(uneven(1_000));
    focus_first(&mut app);
    for row in [700, 12, 998] {
        assert!(reach(app.world_mut(), &row.to_string()));
        next(&mut app);
        next(&mut app);
        let at = places(&mut app)[&row];
        assert!((-1.5..SIGHT).contains(&at), "{row}: {at}");
        assert_eq!(on(&app), 0, "the focus stays");
    }
    assert!(!reach(app.world_mut(), "nowhere"));
}

/// Another width makes every row of another height: the first in sight stays, once it has settled.
#[test]
fn another_width_keeps_what_is_in_sight() {
    let mut app = list_app(uneven(1_000));
    scroll(&mut app, |_| 30_000.0);
    for _ in 0..5 {
        next(&mut app);
    }
    let first = |app: &mut App| {
        let places = places(app);
        let seen = places.into_iter().filter(|(_, at)| *at >= 0.0);
        seen.min_by(|a, b| a.1.total_cmp(&b.1)).unwrap()
    };
    let (row, at) = first(&mut app);
    for (width, taller) in [(300, 1.6), (600, 1.0)] {
        let world = app.world_mut();
        let mut frames = world.query_filtered::<&mut Node, With<Frame>>();
        frames.single_mut(world).unwrap().width = px(width);
        let heights = uneven(1_000).into_iter().map(|high| high * taller);
        world.resource_mut::<Heights>().0 = heights.collect();
        let heights = world.resource::<Heights>().0.clone();
        let mut rows = world.query::<(&RowOf, &mut Node)>();
        for (of, mut node) in rows.iter_mut(world) {
            let of: usize = of.0.parse().unwrap();
            let parts = if of % 11 == 5 { 2.0 } else { 1.0 };
            node.height = px(heights[of] / parts);
        }
        for _ in 0..6 {
            app.update();
        }
        let now = places(&mut app)[&row];
        // The row held is the one before it, cut by the top: this one goes as far as that one grew.
        assert!((now - at).abs() <= 160.0, "{width}: {at} {now}");
        next(&mut app);
        assert_eq!(places(&mut app)[&row], now, "settled");
    }
    assert!((places(&mut app)[&row] - at).abs() <= 2.0, "as it was");
}
