use bevy::ecs::system::RunSystemOnce as _;

use super::*;
use crate::ui::test_support::add_layout;

/// A screen 200 by 100 with Bevy's real layout.
fn app() -> App {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins);
    add_layout(&mut app, UVec2::new(200, 100));
    app
}

/// A node over the whole of what holds it.
fn whole() -> Node {
    Node {
        position_type: PositionType::Absolute,
        width: percent(100),
        height: percent(100),
        ..default()
    }
}

/// A box at `(left, top)`, 40 by 20.
fn at(left: i32, top: i32) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: px(left),
        top: px(top),
        width: px(40),
        height: px(20),
        ..default()
    }
}

/// `node` in `parent`, seen: nothing here tells what is visible.
fn put(app: &mut App, parent: Option<Entity>, node: Node) -> Entity {
    let world = app.world_mut();
    let entity = world.spawn((node, InheritedVisibility::VISIBLE)).id();
    if let Some(parent) = parent {
        world.entity_mut(entity).insert(ChildOf(parent));
    }
    entity
}

fn button(app: &mut App, parent: Entity, name: &str, node: Node) -> Entity {
    let entity = put(app, Some(parent), node);
    app.world_mut().entity_mut(entity).insert(UiButton {
        name: name.to_owned(),
    });
    entity
}

fn misplaced(app: &mut App) -> Vec<String> {
    for _ in 0..3 {
        app.update();
    }
    let told = app
        .world_mut()
        .run_system_once(|buttons: Buttons<'_, '_>| buttons.misplaced())
        .unwrap();
    (told.iter())
        .map(|Misplaced { name, why }| format!("{name}: {why}"))
        .collect()
}

#[test]
fn a_button_in_its_place_is_not_told() {
    let mut app = app();
    let root = put(&mut app, None, whole());
    button(&mut app, root, "a", at(0, 0));
    button(&mut app, root, "beside", at(40, 0));
    button(&mut app, root, "corner", at(160, 80));
    // One in another, as a row that is a button with its own.
    let row = button(&mut app, root, "row", at(0, 40));
    button(&mut app, row, "in it", at(0, 0));
    assert_eq!(misplaced(&mut app), Vec::<String>::new());
}

#[test]
fn a_button_out_of_the_window_cut_or_under_another_is_told() {
    let mut app = app();
    let root = put(&mut app, None, whole());
    button(&mut app, root, "out", at(180, 0));
    button(&mut app, root, "below", at(0, 50));
    button(&mut app, root, "over", at(30, 60));
    let hidden = button(&mut app, root, "hidden", at(190, 90));
    app.world_mut()
        .entity_mut(hidden)
        .insert(InheritedVisibility::HIDDEN);
    let clips = Node {
        overflow: Overflow::clip(),
        ..at(100, 0)
    };
    let clips = put(&mut app, Some(root), clips);
    button(&mut app, clips, "cut", at(10, 0));
    button(&mut app, clips, "gone", at(0, 30));
    assert_eq!(
        misplaced(&mut app),
        [
            "below: under `over`",
            "cut: cut by what holds it",
            "gone: cut by what holds it",
            "out: out of the window",
        ]
    );
}

/// What a column hides is right, and does not lie over what is beside the column; what it shows is judged.
#[test]
fn what_a_column_hides_is_not_told() {
    let mut app = app();
    let root = put(&mut app, None, whole());
    let column = Node {
        overflow: Overflow::scroll_y(),
        height: px(30),
        ..at(0, 0)
    };
    let column = put(&mut app, Some(root), column);
    button(&mut app, column, "half", at(0, 20));
    button(&mut app, column, "far", at(0, 300));
    button(&mut app, root, "after", at(0, 30));
    assert_eq!(misplaced(&mut app), Vec::<String>::new());
    button(&mut app, root, "on it", at(0, 15));
    assert_eq!(
        misplaced(&mut app),
        ["after: under `on it`", "half: under `on it`"]
    );
}

/// What opens over a menu covers its buttons on purpose; two of its own are judged.
#[test]
fn another_layer_covers_on_purpose() {
    let mut app = app();
    let root = put(&mut app, None, whole());
    button(&mut app, root, "menu", at(0, 0));
    let popup = put(&mut app, Some(root), whole());
    app.world_mut().entity_mut(popup).insert(ZIndex(5));
    button(&mut app, popup, "listed", at(10, 0));
    let question = put(&mut app, None, whole());
    app.world_mut().entity_mut(question).insert(GlobalZIndex(1));
    button(&mut app, question, "yes", at(20, 0));
    assert_eq!(misplaced(&mut app), Vec::<String>::new());
    button(&mut app, popup, "too near", at(20, 10));
    assert_eq!(misplaced(&mut app), ["listed: under `too near`"]);
}

/// A row further than the column goes, or larger than what it shows, is never seen whole.
#[test]
fn a_button_that_no_scrolling_shows_is_told() {
    let mut app = app();
    let root = put(&mut app, None, whole());
    let column = Node {
        overflow: Overflow::scroll_y(),
        height: px(30),
        ..at(0, 0)
    };
    let column = put(&mut app, Some(root), column);
    button(&mut app, column, "before", at(0, -40));
    let tall = Node {
        height: px(50),
        ..at(0, 100)
    };
    button(&mut app, column, "tall", tall);
    button(&mut app, column, "far", at(0, 300));
    assert_eq!(
        misplaced(&mut app),
        [
            "before: no scrolling shows it whole",
            "tall: no scrolling shows it whole",
        ]
    );
}

/// A panel in front takes the clicks; one that they go through, or that is behind, does not.
#[test]
fn a_button_under_a_panel_is_told() {
    let mut app = app();
    let root = put(&mut app, None, whole());
    put(&mut app, Some(root), whole());
    let under = button(&mut app, root, "under", at(0, 0));
    // What is in the button is no cover.
    put(&mut app, Some(under), whole());
    let over = put(&mut app, Some(root), whole());
    app.world_mut().entity_mut(over).insert(Pickable::IGNORE);
    assert_eq!(misplaced(&mut app), Vec::<String>::new());
    app.world_mut().entity_mut(over).remove::<Pickable>();
    assert_eq!(misplaced(&mut app), ["under: under a node of the program"]);
}
