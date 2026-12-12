//! The title screen headless: its buttons are found by name and activated as a click, Enter
//! or Space would (`Activate`, from `bevy_ui_widgets::Button`).

use bevy::input_focus::InputFocusPlugin;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;

use super::{PlaySolo, SoloAvailable};
use crate::app_state::AppState;
use crate::session::MenuNotice;
use crate::ui::button::UiButton;

/// How many `PlaySolo` were asked.
#[derive(Resource, Default)]
struct SoloAsked(u32);

fn title_app(solo: bool, notice: Option<&str>) -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        InputFocusPlugin,
        crate::app_state::plugin,
        crate::ui::theme::plugin,
        super::plugin,
    ))
    .init_resource::<SoloAsked>()
    .add_observer(
        |_: On<'_, '_, PlaySolo>, mut asked: ResMut<'_, SoloAsked>| {
            asked.0 += 1;
        },
    );
    if solo {
        app.insert_resource(SoloAvailable);
    }
    if let Some(notice) = notice {
        app.insert_resource(MenuNotice(notice.to_owned()));
    }
    app.update();
    app
}

fn button(app: &mut App, name: &str) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &UiButton)>()
        .iter(world)
        .find(|(_, button)| button.name == name)
        .map(|(entity, _)| entity)
}

fn texts(app: &mut App) -> Vec<String> {
    let world = app.world_mut();
    world
        .query::<&Text>()
        .iter(world)
        .map(|text| text.0.clone())
        .collect()
}

#[test]
fn the_title_offers_solo_only_when_the_binary_can_start_a_world() {
    let mut app = title_app(true, None);
    assert!(button(&mut app, "solo").is_some());
    assert!(button(&mut app, "quit").is_some());
    let mut app = title_app(false, None);
    assert!(button(&mut app, "solo").is_none());
    assert!(button(&mut app, "quit").is_some());
}

#[test]
fn solo_asks_once_and_disables_the_buttons() {
    let mut app = title_app(true, None);
    let solo = button(&mut app, "solo").unwrap();
    app.world_mut().trigger(Activate { entity: solo });
    app.world_mut().trigger(Activate { entity: solo });
    app.update();
    assert_eq!(app.world().resource::<SoloAsked>().0, 1);
    for name in ["solo", "quit"] {
        let entity = button(&mut app, name).unwrap();
        assert!(app.world().entity(entity).contains::<InteractionDisabled>());
    }
}

#[test]
fn quit_exits_the_game() {
    let mut app = title_app(true, None);
    let quit = button(&mut app, "quit").unwrap();
    app.world_mut().trigger(Activate { entity: quit });
    app.update();
    assert_eq!(app.should_exit(), Some(AppExit::Success));
}

/// The last session's notice is shown; the screen goes with the title state.
#[test]
fn the_notice_is_shown_and_the_screen_leaves_with_the_title() {
    let mut app = title_app(true, Some("the world is already open"));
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
    assert!(texts(&mut app).is_empty());
}
