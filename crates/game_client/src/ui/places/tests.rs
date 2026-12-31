//! The displays placed from what the layout says of them, frame after frame. The shipped ones are tried together in
//! `hud`.

use super::own::{Anchor, OwnPlace};
use super::*;
use crate::ui::test_support::{add_layout, bounds, show_in};
use game_content::screens::{Priority, Region};

/// A display of a pack, `size` large, and its shorter form.
fn display(app: &mut App, id: &str, line: u8, size: Vec2, short: Option<Vec2>) -> Entity {
    let place = DisplayPlace {
        at: Region::TopRight,
        line: Some(line),
        order: 0,
        priority: Priority::Normal,
        or: None,
    };
    let node = |size: Vec2| Node {
        position_type: PositionType::Absolute,
        width: px(size.x),
        height: px(size.y),
        ..default()
    };
    let whole = Node {
        position_type: PositionType::Absolute,
        width: percent(100),
        height: percent(100),
        ..default()
    };
    let shown = OverGame {
        id: id.to_owned(),
        place: Some(place),
    };
    let mut root = app.world_mut().spawn((whole, shown));
    root.with_children(|root| {
        let forms = [(false, Some(size)), (true, short)];
        for (short, size) in forms {
            if let Some(size) = size {
                root.spawn((node(size), Form { short }, Visibility::Hidden));
            }
        }
    });
    root.id()
}

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, crate::ui::theme::plugin, plugin))
        .init_resource::<crate::texts::InterfaceSettings>();
    add_layout(&mut app, UVec2::new(1280, 720));
    app
}

/// What is seen of the display `root`: whether it is its shorter form, and where.
fn seen(app: &App, root: Entity) -> Option<(bool, [f32; 2])> {
    let world = app.world();
    let forms = world.get::<Children>(root)?;
    let form =
        (forms.iter()).find(|form| world.get::<Visibility>(*form) != Some(&Visibility::Hidden))?;
    Some((world.get::<Form>(form)?.short, bounds(app, form).min.into()))
}

#[test]
fn a_display_is_seen_only_once_it_has_its_place() {
    let mut app = app();
    let root = display(&mut app, "p:a", 0, Vec2::new(200.0, 40.0), None);
    app.update();
    assert_eq!(seen(&app, root), None);
    show_in(&mut app, UVec2::new(1280, 720), 1.0);
    assert_eq!(seen(&app, root), Some((false, [1068.0, 12.0])));
    // It follows the window.
    show_in(&mut app, UVec2::new(1000, 720), 1.0);
    assert_eq!(seen(&app, root), Some((false, [788.0, 12.0])));
}

#[test]
fn the_others_follow_one_that_changes_or_shows_nothing() {
    let mut app = app();
    let first = display(&mut app, "p:a", 0, Vec2::new(200.0, 40.0), None);
    let second = display(&mut app, "p:b", 1, Vec2::new(200.0, 40.0), None);
    show_in(&mut app, UVec2::new(1280, 720), 1.0);
    assert_eq!(seen(&app, second), Some((false, [1068.0, 60.0])));
    let form = app.world().get::<Children>(first).unwrap()[0];
    app.world_mut().get_mut::<Node>(form).unwrap().height = px(90);
    app.update();
    app.update();
    assert_eq!(seen(&app, second), Some((false, [1068.0, 110.0])));
    // Its condition does not hold any more: `hud::follow` hides its root.
    app.world_mut().get_mut::<Node>(first).unwrap().display = Display::None;
    app.update();
    app.update();
    assert_eq!(seen(&app, first), None);
    assert_eq!(seen(&app, second), Some((false, [1068.0, 12.0])));
}

/// A window too low for two: one is said in less, always the same, and nothing blinks from one form to the other.
#[test]
fn a_shorter_form_takes_the_place_of_the_whole_one_and_stays() {
    let mut app = app();
    display(&mut app, "p:a", 0, Vec2::new(200.0, 400.0), None);
    let short = Some(Vec2::new(60.0, 20.0));
    let second = display(&mut app, "p:b", 1, Vec2::new(200.0, 400.0), short);
    show_in(&mut app, UVec2::new(1280, 720), 1.0);
    for _ in 0..10 {
        assert_eq!(seen(&app, second), Some((true, [1208.0, 420.0])));
        app.update();
    }
    show_in(&mut app, UVec2::new(1280, 1000), 1.0);
    assert_eq!(seen(&app, second), Some((false, [1068.0, 420.0])));
}

#[test]
fn what_has_no_room_is_counted_and_what_is_hidden_is_not() {
    let mut app = app();
    display(&mut app, "p:a", 0, Vec2::new(200.0, 600.0), None);
    let second = display(&mut app, "p:b", 1, Vec2::new(200.0, 400.0), None);
    show_in(&mut app, UVec2::new(1280, 720), 1.0);
    assert_eq!(seen(&app, second), None);
    assert_eq!(*app.world().resource::<LeftOut>(), LeftOut(1));
    let hidden = OwnPlace {
        hidden: true,
        ..OwnPlace::default()
    };
    let mut arrangement = app.world_mut().resource_mut::<Arrangement>();
    arrangement.places.insert("p:b".to_owned(), hidden);
    app.update();
    assert_eq!(*app.world().resource::<LeftOut>(), LeftOut(0));
}

/// While they are arranged, each has a place, whether it shows something or not.
#[test]
fn all_have_a_place_while_they_are_arranged() {
    let mut app = app();
    let hidden = display(&mut app, "p:a", 0, Vec2::new(200.0, 40.0), None);
    let place = app.world().get::<OverGame>(hidden).unwrap().place.unwrap();
    let mut arrangement = app.world_mut().resource_mut::<Arrangement>();
    let own = OwnPlace {
        hidden: true,
        ..OwnPlace::default()
    };
    arrangement.places.insert("p:a".to_owned(), own);
    show_in(&mut app, UVec2::new(1280, 720), 1.0);
    assert_eq!(app.world().resource::<Standing>().rect("p:a"), None);
    app.world_mut().resource_mut::<AlsoPlaced>().0 =
        vec![("p:a".to_owned(), place), ("p:quiet".to_owned(), place)];
    app.update();
    let standing = app.world().resource::<Standing>();
    let at = |id: &str| <[f32; 2]>::from(standing.rect(id).unwrap().min);
    assert_eq!(at("p:a"), [1068.0, 12.0]);
    assert_eq!(at("p:quiet"), [1108.0, 60.0]);
    assert_eq!(standing.shown().count(), 0);
    assert_eq!(seen(&app, hidden), None, "its frame alone is there");
    app.world_mut().resource_mut::<AlsoPlaced>().0.clear();
    app.update();
    assert_eq!(app.world().resource::<Standing>().rect("p:a"), None);
}

/// One without a place is where its file says; the player can hide it all the same.
#[test]
fn an_old_display_is_only_hidden() {
    let mut app = app();
    let old = app
        .world_mut()
        .spawn((
            Node::default(),
            OverGame {
                id: "old:gauge".to_owned(),
                place: None,
            },
        ))
        .with_child(Node::default())
        .id();
    let own = |hidden| OwnPlace {
        from: Anchor::Top,
        hidden,
        ..OwnPlace::default()
    };
    show_in(&mut app, UVec2::new(1280, 720), 1.0);
    let visibility = |app: &App| *app.world().get::<Visibility>(old).unwrap();
    for (hidden, expected) in [(true, Visibility::Hidden), (false, Visibility::Inherited)] {
        let mut arrangement = app.world_mut().resource_mut::<Arrangement>();
        arrangement
            .places
            .insert("old:gauge".to_owned(), own(hidden));
        app.update();
        assert_eq!(visibility(&app), expected);
    }
}
