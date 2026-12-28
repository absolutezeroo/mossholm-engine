//! The keyboard through the menus, with real keys: back where it was in the menu before, held by a
//! question, on the next row when its own is gone.

use bevy::input_focus::InputFocus;
use bevy::ui_widgets::Activate;

use super::*;
use crate::ClientPhase;
use crate::input::action::ActionList;
use crate::settings::{FieldValue, PackOptions, Save, SettingKey, change_setting, store_for_tests};
use crate::ui::button::UiButton;
use crate::ui::test_support::{add_widgets, focus_on, focused, named, tap};

fn app() -> App {
    let (store, _) = store_for_tests(Vec::new());
    let mut app = App::new();
    app.insert_resource(ActionList::with_packs(&PackOptions::default().actions));
    app.add_plugins((MinimalPlugins, crate::app_state::plugin));
    add_widgets(&mut app);
    app.add_plugins((
        crate::session::plugin,
        super::plugin,
        crate::lan::plugin,
        crate::settings::plugin,
    ))
    .add_sub_state::<ClientPhase>()
    .init_resource::<crate::settings::ViewDistance>()
    .init_resource::<crate::shading::fog::FogSettings>()
    .init_resource::<crate::video::VideoSettings>()
    .init_resource::<crate::terrain::far::FarViewSettings>()
    .init_resource::<crate::input::KeyBindings>()
    .insert_resource(SoloAvailable)
    .insert_resource(store);
    app.update();
    app
}

/// Presses the button `name` with the keyboard, then lets the screens follow.
fn enter(app: &mut App, name: &str) {
    let entity = named(app, name);
    focus_on(app, entity);
    tap(app, KeyCode::Enter);
    app.update();
}

fn escape(app: &mut App) {
    tap(app, KeyCode::Escape);
    app.update();
}

/// The name of the focused button, when it is still there.
fn on(app: &App) -> String {
    focused(app)
        .and_then(|entity| app.world().get::<UiButton>(entity))
        .map(|button| button.name.clone())
        .unwrap_or_default()
}

fn screen(app: &App) -> MenuScreen {
    *app.world().resource::<State<MenuScreen>>().get()
}

fn show_worlds(app: &mut App, ids: &[&str]) {
    let worlds = ids.iter().map(|&id| WorldEntry {
        id: id.to_owned(),
        name: format!("World {id}"),
        last_played: None,
        status: if id == "locked" {
            WorldStatus::Locked
        } else {
            WorldStatus::Ready
        },
        packs: Vec::new(),
        mode: None,
        allow_cheats: false,
        cheats_used: false,
    });
    let list = WorldList {
        worlds: worlds.collect(),
        loaded: true,
        ..WorldList::default()
    };
    *app.world_mut().resource_mut::<WorldList>() = list;
    app.update();
}

#[test]
fn a_menu_come_back_to_has_the_focus_on_what_opened_the_other() {
    let mut app = app();
    for name in ["options", "multiplayer", "solo"] {
        enter(&mut app, name);
        assert_ne!(screen(&app), MenuScreen::Main, "{name}");
        escape(&mut app);
        assert_eq!(screen(&app), MenuScreen::Main, "{name}");
        assert_eq!(on(&app), name);
    }
    // Two menus deep, each its own.
    enter(&mut app, "solo");
    enter(&mut app, "new-world");
    assert_eq!(screen(&app), MenuScreen::CreateWorld);
    escape(&mut app);
    assert_eq!(screen(&app), MenuScreen::Solo);
    assert_eq!(on(&app), "new-world");
    escape(&mut app);
    assert_eq!(on(&app), "solo");
}

/// A tool, or a click that gives no focus, opens a menu too.
#[test]
fn what_opened_a_menu_needs_no_focus() {
    let mut app = app();
    let entity = named(&mut app, "options");
    app.world_mut().trigger(Activate { entity });
    app.update();
    app.update();
    assert_eq!(screen(&app), MenuScreen::Options);
    escape(&mut app);
    assert_eq!(on(&app), "options");
}

#[test]
fn the_pause_opened_again_starts_anew() {
    let mut app = app();
    app.world_mut()
        .resource_mut::<NextState<AppState>>()
        .set(AppState::Session);
    app.update();
    app.world_mut()
        .resource_mut::<NextState<ClientPhase>>()
        .set(ClientPhase::InGame);
    app.world_mut().spawn(crate::player::control::LocalPlayer);
    app.update();
    escape(&mut app);
    assert_eq!(on(&app), "resume");
    enter(&mut app, "options");
    escape(&mut app);
    assert_eq!(on(&app), "options");
    // Into the game, and the pause once more: Enter resumes.
    escape(&mut app);
    escape(&mut app);
    assert_eq!(on(&app), "resume");
}

/// Enter pressed twice on Delete deletes nothing, Tab stays among the answers, and Escape goes back to the
/// row.
#[test]
fn a_question_holds_the_keyboard() {
    let mut app = app();
    enter(&mut app, "solo");
    show_worlds(&mut app, &["a", "b", "c"]);
    enter(&mut app, "delete:b");
    assert_eq!(on(&app), "cancel-delete");
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..5 {
        tap(&mut app, KeyCode::Tab);
        seen.insert(on(&app));
    }
    let seen: Vec<String> = seen.into_iter().collect();
    assert_eq!(seen, ["cancel-delete", "confirm-delete"]);

    // The list read again while it asks: the answer the player was on keeps the focus.
    let confirm = named(&mut app, "confirm-delete");
    focus_on(&mut app, confirm);
    show_worlds(&mut app, &["c", "a", "b"]);
    assert_eq!(on(&app), "confirm-delete");

    // A click beside the buttons, and one on a button behind.
    app.world_mut().resource_mut::<InputFocus>().clear();
    app.update();
    app.update();
    assert_eq!(on(&app), "cancel-delete");
    let behind = named(&mut app, "back");
    focus_on(&mut app, behind);
    app.update();
    assert_eq!(on(&app), "cancel-delete");

    escape(&mut app);
    assert_eq!(on(&app), "delete:b");
    // It holds nothing any more.
    let back = named(&mut app, "back");
    focus_on(&mut app, back);
    app.update();
    assert_eq!(on(&app), "back");
}

#[test]
fn the_row_after_a_deleted_one_takes_the_focus() {
    let mut app = app();
    enter(&mut app, "solo");
    show_worlds(&mut app, &["a", "b", "locked", "c"]);
    enter(&mut app, "delete:b");
    enter(&mut app, "confirm-delete");
    assert_eq!(on(&app), "delete:b", "until it is gone");
    // In another order, and past what cannot be deleted.
    show_worlds(&mut app, &["c", "locked", "a"]);
    assert_eq!(on(&app), "delete:c");
    show_worlds(&mut app, &["locked", "a"]);
    assert_eq!(on(&app), "delete:a");
    show_worlds(&mut app, &[]);
    let left = on(&app);
    assert!(["new-world", "back"].contains(&left.as_str()), "{left}");
}

/// The question over every screen: held as the others, then the focus is on the same widget as before.
#[test]
fn the_display_question_gives_the_focus_back() {
    let mut app = app();
    enter(&mut app, "options");
    let done = named(&mut app, "done");
    focus_on(&mut app, done);
    let exclusive = FieldValue::Text("exclusive".to_owned());
    let mode = SettingKey::new("video", "display_mode");
    change_setting(app.world_mut(), mode, Some(exclusive), Save::Now).unwrap();
    app.update();
    assert_eq!(on(&app), "revert-display");
    for _ in 0..3 {
        tap(&mut app, KeyCode::Tab);
        assert!(on(&app).ends_with("-display"), "{}", on(&app));
    }
    escape(&mut app);
    assert_eq!(focused(&app), Some(done));
    assert_eq!(screen(&app), MenuScreen::Options);
}
