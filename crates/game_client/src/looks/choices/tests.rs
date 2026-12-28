//! The choices in the shipped looks: every pack's drawing of them stands in every window.

use bevy::ecs::system::RunSystemOnce;

use super::*;
use crate::ui::test_support::{
    WINDOWS, add_layout, add_widgets, bounds, focused, show_in, wear_shipped,
};

#[derive(Component)]
struct Menu;

/// A page with a dropdown of `count` choices at its bottom, as the shipped packs draw it.
fn page(count: usize) -> App {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins).init_resource::<Texts>();
    add_widgets(&mut app);
    app.add_plugins((popup::plugin, choice::plugin, super::plugin));
    wear_shipped(&mut app);
    add_layout(&mut app, UVec2::new(1280, 720));
    app.world_mut()
        .run_system_once(
            move |sources: Sources<'_>, mut commands: Commands<'_, '_>| {
                let menu = sources.menus.0.get("title").unwrap();
                let widget = |_: &mut EntityCommands<'_>, _: &str, _: Option<&Item>| {
                    Some(Widget::Cycler {
                        choices: (0..count).map(|word| format!("Choice {word}")).collect(),
                        selected: count - 1,
                    })
                };
                let mut builder = Builder {
                    parts: sources.parts(),
                    facts: Facts {
                        widget: &widget,
                        ..Facts::quiet(Color::NONE)
                    },
                    look: &menu.look,
                    pack: &menu.pack,
                    focused: false,
                    over_game: false,
                    gauges: None,
                };
                let element: Element = ron::from_str(r#"(kind: Dropdown(of: "it"))"#).unwrap();
                let root = Node {
                    width: percent(100),
                    height: vh(100),
                    align_items: AlignItems::End,
                    ..default()
                };
                commands.spawn((Menu, root)).with_children(|root| {
                    builder.element(root, &element, Within::default());
                });
            },
        )
        .unwrap();
    app.update();
    app
}

fn with<C: Component>(app: &mut App) -> Vec<Entity> {
    let world = app.world_mut();
    let mut found = world.query_filtered::<Entity, With<C>>();
    found.iter(world).collect()
}

#[test]
fn what_opens_is_in_the_window_and_shows_the_choice_made() {
    for count in [1, 6, 60] {
        let mut app = page(count);
        let opener = with::<Opens>(&mut app)[0];
        app.world_mut().trigger(Activate { entity: opener });
        app.update();
        for size in WINDOWS {
            show_in(&mut app, size, 1.0);
            let window = Rect::from_corners(Vec2::ZERO, size.as_vec2()).inflate(1.0);
            let shield = with::<Over>(&mut app)[0];
            let over = *app.world().get::<Over>(shield).unwrap();
            let popup = bounds(&app, over.shown);
            assert!(!popup.is_empty(), "{count} in {size}");
            assert!(
                window.contains(popup.min) && window.contains(popup.max),
                "{count} in {size}: {popup:?}"
            );
            assert_eq!(with::<Chooses>(&mut app).len(), count);
        }
        let made = focused(&app).unwrap();
        assert_eq!(app.world().get::<Chooses>(made).unwrap().index, count - 1);
    }
}

/// Every drawing the packs ship can be used: the engine's alone, then with the game's over it.
#[test]
fn the_choices_of_the_engine_say_how_both_are_drawn() {
    for radio in [false, true] {
        let drawing = by_default(&Menus::default(), radio).unwrap();
        assert!(!drawing.element.children.is_empty());
        assert_eq!(popup_of(&drawing).is_some(), !radio);
    }
}
