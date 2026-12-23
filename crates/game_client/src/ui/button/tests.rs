//! The themed buttons laid out by Bevy, without a window: a label never leaves its button; and
//! pressed by both Enter keys.

use super::super::tabs::spawn_tabs;
use super::super::test_support::{add_layout, bounds, focus_on, kit_app, named, tap, theme};
use super::*;

/// Lays out what `spawn` puts in a centred column of `width` pixels.
fn laid_out(width: u32, spawn: impl FnOnce(&mut ChildSpawnerCommands<'_>, &UiTheme)) -> App {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_plugins(super::super::theme::plugin);
    add_layout(&mut app, UVec2::new(width, 720));
    let theme = theme(&app);
    app.world_mut()
        .commands()
        .spawn(Node {
            width: percent(100),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            ..default()
        })
        .with_children(|column| spawn(column, &theme));
    app.update();
    app
}

/// Where the button `name` and its label stand.
fn face_and_label(app: &mut App, name: &str) -> (Rect, Rect) {
    let button = named(app, name);
    let label = app.world().get::<Children>(button).unwrap()[0];
    (bounds(app, button), bounds(app, label))
}

fn holds(face: Rect, label: Rect) -> bool {
    face.contains(label.min) && face.contains(label.max)
}

/// Failed before: every button had a fixed width, so "Back up and remove" wrapped out of its
/// 140 pixels, as did a pack's tab, a world's name on the network or a key's.
#[test]
fn a_label_longer_than_its_button_widens_it() {
    let long = "a label of well over thirty characters";
    let mut app = laid_out(1280, |column, theme| {
        column.spawn(button("button", long, theme));
        column.spawn(compact_button("compact", "Back up and remove", theme));
        column.spawn(wide_button("wide", long, theme));
        column.spawn(row_button("row", long, theme));
        column.spawn(key_button("key", long, theme));
        spawn_tabs(column, &[("tab", long), ("other", "Other")], 0, theme);
        column.spawn(compact_button("short", "Play", theme));
    });
    let theme = theme(&app);
    for (name, font_size) in [
        ("button", theme.button_font_size),
        ("compact", theme.button_font_size),
        ("wide", theme.button_font_size),
        ("row", theme.row_font_size),
        ("key", theme.row_font_size),
        ("tab", theme.row_font_size),
    ] {
        let (face, label) = face_and_label(&mut app, name);
        assert!(holds(face, label), "{name}: {label:?} in {face:?}");
        assert!(label.height() < font_size * 2.0, "{name}: on one line");
    }
    // A short label leaves the buttons of a row alike.
    let (short, _) = face_and_label(&mut app, "short");
    assert_eq!(
        short.size(),
        Vec2::new(theme.compact_button_width, theme.button_height)
    );
}

/// Failed before (audit A75): the numeric keypad's Enter pressed nothing.
#[test]
fn both_enter_keys_press_the_focused_button() {
    #[derive(Resource, Default)]
    struct Activations(u32);

    let mut app = kit_app();
    app.init_resource::<Activations>().add_observer(
        |_: On<'_, '_, Activate>, mut count: ResMut<'_, Activations>| {
            count.0 += 1;
        },
    );
    let theme = theme(&app);
    let entity = app.world_mut().spawn(button("go", "Go", &theme)).id();
    focus_on(&mut app, entity);
    tap(&mut app, KeyCode::Enter);
    assert_eq!(app.world().resource::<Activations>().0, 1);
    tap(&mut app, KeyCode::NumpadEnter);
    assert_eq!(app.world().resource::<Activations>().0, 2);
    app.world_mut()
        .entity_mut(entity)
        .insert(InteractionDisabled);
    tap(&mut app, KeyCode::NumpadEnter);
    assert_eq!(app.world().resource::<Activations>().0, 2, "disabled");
}

/// In a window narrower than the label, the button stays in the window and grows downwards.
#[test]
fn a_label_longer_than_the_window_wraps_in_its_button() {
    let mut app = laid_out(500, |column, theme| {
        column.spawn(wide_button(
            "wide",
            "192.168.100.200:50000  a world with quite a long name",
            theme,
        ));
    });
    let (face, label) = face_and_label(&mut app, "wide");
    assert!(holds(face, label), "{label:?} in {face:?}");
    assert!(face.min.x >= 0.0 && face.max.x <= 500.0, "{face:?}");
}
