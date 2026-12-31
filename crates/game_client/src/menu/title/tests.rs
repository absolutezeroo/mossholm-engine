//! The title's main screen headless: its buttons are found by name and activated as a click,
//! Enter or Space would (`Activate`, from `bevy_ui_widgets::Button`).

use bevy::input_focus::InputFocusPlugin;
use bevy::prelude::*;
use bevy::ui_widgets::Activate;

use super::super::{MenuScreen, SoloRequest};
use super::SoloAvailable;
use crate::app_state::AppState;
use crate::session::MenuNotice;
use crate::ui::button::UiButton;

/// The menus headless, on the title, with the requests they make recorded.
pub(in crate::menu) fn menu_app(solo: bool, notice: Option<&str>) -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        InputFocusPlugin,
        crate::app_state::plugin,
        crate::ui::theme::plugin,
        crate::menu::plugin,
        crate::lan::plugin,
    ))
    // The pause menu's source state (the net plugin's in the real app).
    .add_sub_state::<crate::ClientPhase>()
    // The keys the pause menu reads (a headless app has no input plugin).
    .init_resource::<ButtonInput<KeyCode>>()
    .init_resource::<Requests>()
    .add_observer(
        |request: On<'_, '_, SoloRequest>, mut requests: ResMut<'_, Requests>| {
            requests.0.push(request.event().clone());
        },
    );
    if solo {
        app.insert_resource(SoloAvailable);
    }
    if let Some(notice) = notice {
        app.insert_resource(MenuNotice(notice.to_owned()));
    }
    let mut menus = app.world_mut().resource_mut::<crate::looks::Menus>();
    crate::ui::test_support::delete_in_the_rows(&mut menus);
    app.update();
    app
}

/// The `SoloRequest`s asked so far.
#[derive(Resource, Default)]
pub(in crate::menu) struct Requests(pub Vec<SoloRequest>);

pub(in crate::menu) fn button(app: &mut App, name: &str) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &UiButton)>()
        .iter(world)
        .find(|(_, button)| button.name == name)
        .map(|(entity, _)| entity)
}

/// Activates the button `name` as a click would, then runs a frame.
pub(in crate::menu) fn press(app: &mut App, name: &str) {
    let entity = button(app, name).unwrap_or_else(|| panic!("no button `{name}`"));
    app.world_mut().trigger(Activate { entity });
    app.update();
}

pub(in crate::menu) fn texts(app: &mut App) -> Vec<String> {
    let world = app.world_mut();
    world
        .query::<&Text>()
        .iter(world)
        .map(|text| text.0.clone())
        .collect()
}

pub(in crate::menu) fn screen(app: &App) -> MenuScreen {
    *app.world().resource::<State<MenuScreen>>().get()
}

/// The start-up may have two things to tell (a faulty settings file, why the last run closed):
/// neither takes the other's place.
#[test]
fn the_first_title_shows_everything_the_start_up_has_to_tell() {
    let mut start_up = App::new();
    for text in ["the settings", "the last run"] {
        crate::session::tell_at_start(&mut start_up, &[text.to_owned().into()]);
    }
    let notice = start_up.world().resource::<MenuNotice>().0.clone();
    let mut app = menu_app(true, Some(&notice));
    let shown = "the settings\n\nthe last run".to_owned();
    assert!(texts(&mut app).contains(&shown), "{notice:?}");
}

#[test]
fn the_title_offers_solo_only_when_the_binary_can_start_a_world() {
    let mut app = menu_app(true, None);
    assert!(button(&mut app, "solo").is_some());
    assert!(button(&mut app, "multiplayer").is_some());
    assert!(button(&mut app, "quit").is_some());
    let mut app = menu_app(false, None);
    assert!(button(&mut app, "solo").is_none());
    assert!(button(&mut app, "quit").is_some());
}

#[test]
fn solo_opens_the_world_list_which_asks_for_the_worlds() {
    let mut app = menu_app(true, None);
    press(&mut app, "solo");
    app.update();
    assert_eq!(screen(&app), MenuScreen::Solo);
    assert!(button(&mut app, "solo").is_none(), "the main screen left");
    assert_eq!(app.world().resource::<Requests>().0, [SoloRequest::Refresh]);
}

/// A player who reports a defect reads there which build they have (audit 2, QUALITE-02).
#[test]
fn the_title_shows_the_programs_version() {
    let mut app = menu_app(false, None);
    assert!(texts(&mut app).contains(&game_content::program_version()));
}

#[test]
fn quit_exits_the_game() {
    let mut app = menu_app(true, None);
    press(&mut app, "quit");
    assert_eq!(app.should_exit(), Some(AppExit::Success));
}

/// The last session's notice is shown; the screen goes with the title state.
#[test]
fn the_notice_is_shown_and_the_screen_leaves_with_the_title() {
    let mut app = menu_app(true, Some("the world is already open"));
    assert!(
        texts(&mut app)
            .iter()
            .any(|text| text == "the world is already open")
    );
    app.world_mut()
        .resource_mut::<NextState<AppState>>()
        .set(AppState::Session);
    app.update();
    assert!(button(&mut app, "quit").is_none());
    // The session's loading screen replaces the title's texts.
    assert!(
        !texts(&mut app)
            .iter()
            .any(|text| text == "the world is already open")
    );
}

/// The shipped title in every window, saying why the last session ended.
#[test]
fn every_button_of_the_shipped_title_can_be_used() {
    use crate::ui::test_support::{
        WINDOWS, add_layout, add_layout_of_menus, assert_reachable, show_in, wear_shipped,
        with_largest_words,
    };

    let mut app = menu_app(true, None);
    add_layout_of_menus(&mut app);
    wear_shipped(&mut app);
    add_layout(&mut app, UVec2::new(1280, 720));
    app.insert_resource(MenuNotice("the server closed the connection".to_owned()));
    // Built again, with the packs' look.
    press(&mut app, "solo");
    app.update();
    press(&mut app, "back");
    app.update();
    assert_eq!(screen(&app), MenuScreen::Main);
    for largest in [false, true] {
        with_largest_words(&mut app, largest);
        for size in WINDOWS {
            for factor in [0.5, 1.0, 1.5] {
                show_in(&mut app, size, factor);
                assert_reachable(&mut app, &format!("{size} at {factor}, {largest}"));
            }
        }
    }
}
