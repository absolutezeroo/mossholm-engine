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
                    pixels: OF_MENUS,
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

/// A choice that a mod's screen asks for, in a window, drawn by its own look or by the menus'.
fn of_a_mod(element: &str, refused: usize) -> App {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins).init_resource::<Texts>();
    add_widgets(&mut app);
    app.add_plugins((popup::plugin, choice::plugin, super::plugin));
    wear_shipped(&mut app);
    add_layout(&mut app, UVec2::new(1280, 720));
    let element: Element = ron::from_str(element).unwrap();
    let radio = matches!(element.kind, ElementKind::Radio { .. });
    let asks = ScreenChoice {
        element: Arc::new(element),
        pack: "ns".to_owned(),
        source: String::new(),
        scale: 3.0,
        choice: UiChoice {
            name: "screen:way".to_owned(),
            choices: ["Left", "Right", "Back"].map(str::to_owned).to_vec(),
            selected: 0,
            refused: BTreeMap::from([(refused, "Shut".to_owned())]),
            radio,
        },
    };
    let root = Node {
        width: percent(100),
        height: vh(100),
        ..default()
    };
    app.world_mut()
        .spawn(root)
        .with_child((Node::default(), asks));
    app.update();
    app
}

fn is_disabled(app: &App, entity: Entity) -> bool {
    app.world().get::<InteractionDisabled>(entity).is_some()
}

#[test]
fn a_refused_option_of_a_screen_is_not_made_and_says_why() {
    let mut app = of_a_mod(r#"(kind: Radio(of: "way"))"#, 1);
    let widget = with::<UiChoice>(&mut app)[0];
    let buttons = choice::buttons(app.world(), widget);
    let disabled: Vec<bool> = buttons.iter().map(|(_, b)| is_disabled(&app, *b)).collect();
    assert_eq!(disabled, [false, true, false]);
    let made = |app: &App| app.world().get::<UiChoice>(widget).unwrap().selected;
    for (index, expected) in [(1, 0), (2, 2)] {
        let buttons = choice::buttons(app.world(), widget);
        let entity = buttons[index].1;
        app.world_mut().trigger(Activate { entity });
        app.update();
        assert_eq!(made(&app), expected);
    }
}

/// What a look draws itself is in its own pixels, and its opener waits as the choice does.
#[test]
fn a_screens_own_drawing_is_in_its_pixels() {
    let own = r#"(kind: Radio(of: "way"), children: [(
        kind: Button(on_click: [Do("choose")]),
        layout: (width: Some(Px(20)), height: Some(Px(10))),
        children: [(kind: Text(value: Some("choice")))],
    )])"#;
    let mut app = of_a_mod(own, 1);
    let widget = with::<UiChoice>(&mut app)[0];
    let (_, button) = choice::buttons(app.world(), widget)[0];
    let node = app.world().get::<Node>(button).unwrap();
    assert_eq!((node.width, node.height), (px(60), px(30)));
    app.world_mut()
        .entity_mut(widget)
        .insert(InteractionDisabled);
    app.update();
    let all = choice::buttons(app.world(), widget);
    assert!(all.iter().all(|(_, button)| is_disabled(&app, *button)));
    app.world_mut()
        .entity_mut(widget)
        .remove::<InteractionDisabled>();
    app.update();
    let left: Vec<bool> = all.iter().map(|(_, b)| is_disabled(&app, *b)).collect();
    assert_eq!(left, [false, true, false], "the refused one still is");
}
