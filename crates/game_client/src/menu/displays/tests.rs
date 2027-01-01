//! The screen where the displays are arranged, with real keys and what the picking tells of a drag.

use bevy::camera::NormalizedRenderTarget;
use bevy::ecs::system::RunSystemOnce;
use bevy::picking::backend::HitData;
use bevy::picking::events::Pointer;
use bevy::picking::pointer::{Location, PointerId};
use bevy::window::PrimaryWindow;

use super::super::tests::{app, enter, escape, on};
use super::*;
use crate::ClientPhase;
use crate::app_state::AppState;
use crate::ui::places::own::Anchor;
use crate::ui::test_support::{focus_on, named};

/// In game, the screen open, over the engine's own displays. Its window is 1280 by 720.
fn arranging() -> App {
    let mut app = app();
    // Bevy's sliders read it for whatever is dragged.
    app.init_resource::<UiScale>();
    app.world_mut()
        .resource_mut::<NextState<AppState>>()
        .set(AppState::Session);
    app.update();
    app.world_mut()
        .resource_mut::<NextState<ClientPhase>>()
        .set(ClientPhase::InGame);
    app.world_mut().spawn(crate::local_player::LocalPlayer);
    app.update();
    escape(&mut app);
    enter(&mut app, "arrange");
    for _ in 0..3 {
        app.update();
    }
    app
}

fn pause(app: &App) -> Pause {
    *app.world().resource::<State<Pause>>().get()
}

fn handle(app: &mut App, id: &str) -> Entity {
    let world = app.world_mut();
    let mut handles = world.query::<(Entity, &Handle)>();
    let found = handles.iter(world).find(|(_, handle)| handle.0 == id);
    found.unwrap_or_else(|| panic!("no frame over {id}")).0
}

fn own(app: &App, id: &str) -> OwnPlace {
    app.world().resource::<Arrangement>().of(id)
}

/// Where the display `id` stands, its upper left corner.
fn at(app: &App, id: &str) -> [f32; 2] {
    let standing = app.world().resource::<Standing>();
    standing.rect(id).unwrap().min.into()
}

fn key(app: &mut App, key_code: KeyCode, logical_key: Key, state: ButtonState) {
    let world = app.world_mut();
    let window = world
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .single(world)
        .unwrap();
    world.write_message(KeyboardInput {
        key_code,
        logical_key,
        state,
        text: None,
        repeat: false,
        window,
    });
    app.update();
}

/// Presses and releases a key, then lets the displays follow.
fn tap(app: &mut App, code: KeyCode, typed: Key) {
    key(app, code, typed.clone(), ButtonState::Pressed);
    key(app, code, typed, ButtonState::Released);
    app.update();
}

fn undo_keys(app: &mut App) {
    key(
        app,
        KeyCode::ControlLeft,
        Key::Control,
        ButtonState::Pressed,
    );
    // Where it is on a French keyboard.
    tap(app, KeyCode::KeyW, Key::Character("z".into()));
    key(
        app,
        KeyCode::ControlLeft,
        Key::Control,
        ButtonState::Released,
    );
}

fn pointer() -> Pointer {
    let place = Location {
        target: NormalizedRenderTarget::None {
            width: 1,
            height: 1,
        },
        position: Vec2::ZERO,
    };
    Pointer::new(PointerId::Mouse, place)
}

fn drag(app: &mut App, entity: Entity, steps: &[Vec2]) {
    let button = PointerButton::Primary;
    let world = app.world_mut();
    world.trigger(PointerDragStart {
        entity,
        pointer: pointer(),
        button,
        hit: HitData::new(Entity::PLACEHOLDER, 0.0, None, None),
    });
    app.update();
    for &distance in steps {
        app.world_mut().trigger(PointerDrag {
            entity,
            pointer: pointer(),
            button,
            distance,
            delta: Vec2::ZERO,
        });
        app.update();
        app.update();
    }
}

fn drop_at(app: &mut App, entity: Entity, distance: Vec2) {
    app.world_mut().trigger(PointerDragEnd {
        entity,
        pointer: pointer(),
        button: PointerButton::Primary,
        distance,
    });
    app.update();
    app.update();
}

#[test]
fn every_display_has_a_frame_and_escape_goes_back_to_the_pause() {
    let mut app = arranging();
    assert_eq!(pause(&app), Pause::Arranging);
    assert_eq!(on(&app), "arrange-done");
    let world = app.world_mut();
    let mut names: Vec<String> = world
        .query::<(&Handle, &Visibility)>()
        .iter(world)
        .filter(|(_, visibility)| **visibility != Visibility::Hidden)
        .map(|(handle, _)| handle.0.clone())
        .collect();
    names.sort();
    // Those that say nothing now too, and not what says that there is no room.
    let all = ["block_bar", "messages", "notices", "statuses", "subtitles"];
    assert_eq!(names, all);
    escape(&mut app);
    assert_eq!(pause(&app), Pause::Paused);
    assert_eq!(on(&app), "arrange");
    let world = app.world_mut();
    assert_eq!(world.query::<&Handle>().iter(world).count(), 0);
    assert!(world.resource::<AlsoPlaced>().0.is_empty());
}

#[test]
fn a_display_is_moved_sized_hidden_and_undone_with_the_keys() {
    let mut app = arranging();
    let statuses = handle(&mut app, "statuses");
    focus_on(&mut app, statuses);
    let [left, top] = at(&app, "statuses");
    tap(&mut app, KeyCode::ArrowLeft, Key::ArrowLeft);
    tap(&mut app, KeyCode::ArrowDown, Key::ArrowDown);
    assert_eq!(at(&app, "statuses"), [left - 8.0, top + 8.0]);
    key(
        &mut app,
        KeyCode::ShiftLeft,
        Key::Shift,
        ButtonState::Pressed,
    );
    tap(&mut app, KeyCode::ArrowDown, Key::ArrowDown);
    key(
        &mut app,
        KeyCode::ShiftLeft,
        Key::Shift,
        ButtonState::Released,
    );
    assert_eq!(at(&app, "statuses"), [left - 8.0, top + 9.0]);
    assert_eq!(own(&app, "statuses").from, Anchor::TopRight);

    tap(&mut app, KeyCode::Equal, Key::Character("+".into()));
    assert_eq!(own(&app, "statuses").size, 110);
    tap(&mut app, KeyCode::Minus, Key::Character("-".into()));
    tap(&mut app, KeyCode::Delete, Key::Delete);
    assert!(own(&app, "statuses").hidden);
    // Its frame stays, for it to be shown again.
    at(&app, "statuses");
    undo_keys(&mut app);
    assert!(!own(&app, "statuses").hidden);
    assert_eq!(at(&app, "statuses"), [left - 8.0, top + 9.0]);
    tap(&mut app, KeyCode::Backspace, Key::Backspace);
    assert!(app.world().resource::<Arrangement>().places.is_empty());
    assert_eq!(at(&app, "statuses"), [left, top]);
    // More than was done.
    for _ in 0..12 {
        undo_keys(&mut app);
    }
    assert!(app.world().resource::<Arrangement>().places.is_empty());
}

#[test]
fn a_warning_is_moved_and_never_hidden() {
    let mut app = arranging();
    let notices = handle(&mut app, "notices");
    focus_on(&mut app, notices);
    tap(&mut app, KeyCode::Delete, Key::Delete);
    assert!(!own(&app, "notices").hidden);
    let hide = named(&mut app, "arrange-hide");
    assert!(app.world().get::<InteractionDisabled>(hide).is_some());
    tap(&mut app, KeyCode::ArrowDown, Key::ArrowDown);
    assert_ne!(own(&app, "notices"), OwnPlace::default());
}

/// The buttons act on the display whose frame was used last, though they have the focus by then.
#[test]
fn the_buttons_do_what_the_keys_do() {
    let mut app = arranging();
    for name in [
        "arrange-larger",
        "arrange-hide",
        "arrange-undo",
        "arrange-reset",
    ] {
        let button = named(&mut app, name);
        assert!(
            app.world().get::<InteractionDisabled>(button).is_some(),
            "{name} with nothing chosen"
        );
    }
    let subtitles = handle(&mut app, "subtitles");
    focus_on(&mut app, subtitles);
    app.update();
    enter(&mut app, "arrange-larger");
    enter(&mut app, "arrange-larger");
    enter(&mut app, "arrange-hide");
    let changed = own(&app, "subtitles");
    assert_eq!((changed.size, changed.hidden), (120, true));
    app.update();
    enter(&mut app, "arrange-undo");
    assert!(!own(&app, "subtitles").hidden);
    enter(&mut app, "arrange-reset-all");
    assert!(app.world().resource::<Arrangement>().places.is_empty());
    enter(&mut app, "arrange-done");
    assert_eq!(pause(&app), Pause::Paused);
}

#[test]
fn a_frame_is_dragged_holds_to_an_edge_and_is_one_change() {
    let mut app = arranging();
    let messages = handle(&mut app, "messages");
    let [left, top] = at(&app, "messages");
    let away = Vec2::new(-301.0, -205.0);
    drag(&mut app, messages, &[Vec2::new(-40.0, -9.0), away]);
    drop_at(&mut app, messages, away);
    assert_eq!(at(&app, "messages"), [left - 301.0, top - 205.0]);
    undo_keys(&mut app);
    assert!(app.world().resource::<Arrangement>().places.is_empty());

    // Out of the window, then nearly back: it holds to the margin of the edges.
    let up = Vec2::new(0.0, 15.0 - top);
    drag(&mut app, messages, &[Vec2::new(5_000.0, 5_000.0), up]);
    drop_at(&mut app, messages, up);
    assert_eq!(at(&app, "messages"), [left, 12.0]);
    // Another button of the mouse, and the end of a drag that never began.
    let before = own(&app, "messages");
    drop_at(&mut app, messages, Vec2::new(-400.0, 0.0));
    assert_eq!(own(&app, "messages"), before);
}

/// Escape in the middle of a drag: what was done stays, and the end of the drag does nothing more.
#[test]
fn leaving_ends_a_drag() {
    let mut app = arranging();
    let messages = handle(&mut app, "messages");
    drag(&mut app, messages, &[Vec2::new(-300.0, -200.0)]);
    let moved = own(&app, "messages");
    assert_ne!(moved, OwnPlace::default());
    escape(&mut app);
    assert_eq!(pause(&app), Pause::Paused);
    assert_eq!(own(&app, "messages"), moved);
    assert!(app.world().resource::<Editing>().dragged.is_none());
    enter(&mut app, "arrange");
    assert!(app.world().resource::<Editing>().before.is_empty());
}

/// The shipped screen in every window: each of its buttons can be used.
#[test]
fn every_button_of_the_shipped_screen_can_be_used() {
    use crate::ui::test_support::{
        WINDOWS, add_layout, add_layout_of_menus, assert_reachable, show_in, wear_shipped,
    };

    let mut app = App::new();
    app.add_plugins((MinimalPlugins, crate::ui::theme::plugin))
        .init_resource::<Texts>();
    add_layout_of_menus(&mut app);
    wear_shipped(&mut app);
    add_layout(&mut app, UVec2::new(1280, 720));
    app.world_mut().run_system_once(open).unwrap();
    for size in WINDOWS {
        for factor in [0.5, 1.0, 1.5] {
            show_in(&mut app, size, factor);
            assert_reachable(&mut app, &format!("{size} at {factor}"));
        }
    }
}
