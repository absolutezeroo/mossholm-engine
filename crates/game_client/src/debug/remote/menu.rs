//! `game/menu`: the menus as a player sees them, and their buttons pressed as a click would
//! (step M0-4b): `cargo xtask menu-check` drives the real game through it. Parameters, all
//! optional: `fill` (`{"field": name, "text": text}`: replaces a form field's text, as typing
//! would; applied first), `activate` (a button's `UiButton` name, e.g. `"solo"`: triggers its
//! `Activate`, exactly what `bevy_ui_widgets::Button` triggers on a click; a disabled or
//! missing button is an error), `leave` (`true`: leaves the session, `LeaveSession`, as the
//! pause menu will).
//!
//! Returns `{state, screen, phase, notice, buttons}`: the `AppState` (`title`, `session`,
//! `leaving`), the title's screen (`main`, `solo`, `create_world`, `multiplayer`) else `null`, the
//! `ClientPhase` in a session (`offline`, `connecting`, `awaiting_announce`,
//! `loading_content`, `in_game`) else `null`, the title's notice or `null`, and the buttons
//! on screen (`{name, disabled}`, sorted by name), as they were before this request acted.

use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;
use bevy_remote::{BrpError, BrpResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{add_method, invalid_params, parse_params, to_result};
use crate::ClientPhase;
use bevy::text::{EditableText, TextEdit};

use crate::app_state::AppState;
use crate::menu::{MenuScreen, UiField};
use crate::session::{LeaveSession, MenuNotice};
use crate::ui::button::UiButton;

pub const METHOD: &str = "game/menu";

pub fn plugin(app: &mut App) {
    add_method(app, METHOD, menu);
}

#[derive(Deserialize, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Params {
    pub fill: Option<Fill>,
    pub activate: Option<String>,
    #[serde(default)]
    pub leave: bool,
}

#[derive(Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Fill {
    pub field: String,
    pub text: String,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct ButtonJson {
    pub name: String,
    pub disabled: bool,
}

#[derive(Serialize, Debug)]
pub struct Answer {
    pub state: &'static str,
    pub screen: Option<&'static str>,
    pub phase: Option<&'static str>,
    pub notice: Option<String>,
    pub buttons: Vec<ButtonJson>,
}

#[derive(thiserror::Error, Debug, Clone, PartialEq)]
pub enum MenuError {
    #[error("no button named `{0}` on screen")]
    NoButton(String),
    #[error("the button `{0}` is disabled")]
    Disabled(String),
    #[error("not in a session: nothing to leave")]
    NotInSession,
    #[error("no field named `{0}` on screen")]
    NoField(String),
    #[error("the text is longer than the field `{0}` takes")]
    TooLong(String),
}

impl From<MenuError> for BrpError {
    fn from(error: MenuError) -> Self {
        invalid_params(error)
    }
}

pub fn state_name(state: AppState) -> &'static str {
    match state {
        AppState::Title => "title",
        AppState::Session => "session",
        AppState::Leaving => "leaving",
    }
}

pub fn screen_name(screen: MenuScreen) -> &'static str {
    match screen {
        MenuScreen::Main => "main",
        MenuScreen::Solo => "solo",
        MenuScreen::CreateWorld => "create_world",
        MenuScreen::Multiplayer => "multiplayer",
    }
}

pub fn phase_name(phase: ClientPhase) -> &'static str {
    match phase {
        ClientPhase::Offline => "offline",
        ClientPhase::Connecting => "connecting",
        ClientPhase::AwaitingAnnounce => "awaiting_announce",
        ClientPhase::LoadingContent => "loading_content",
        ClientPhase::InGame => "in_game",
    }
}

fn menu(
    In(params): In<Option<Value>>,
    state: Res<'_, State<AppState>>,
    screen: Option<Res<'_, State<MenuScreen>>>,
    phase: Option<Res<'_, State<ClientPhase>>>,
    notice: Option<Res<'_, MenuNotice>>,
    buttons: Query<'_, '_, (Entity, &UiButton, Has<InteractionDisabled>)>,
    mut fields: Query<'_, '_, (&UiField, &mut EditableText)>,
    mut commands: Commands<'_, '_>,
) -> BrpResult {
    let params: Params = parse_params(params)?;
    if let Some(fill) = &params.fill {
        let (_, mut editable) = fields
            .iter_mut()
            .find(|(field, _)| field.name == fill.field)
            .ok_or_else(|| MenuError::NoField(fill.field.clone()))?;
        if editable
            .max_characters
            .is_some_and(|max| fill.text.chars().count() > max)
        {
            return Err(MenuError::TooLong(fill.field.clone()).into());
        }
        editable.editor.set_text(&fill.text);
        editable.queue_edit(TextEdit::TextEnd(false));
    }
    let mut listed: Vec<ButtonJson> = buttons
        .iter()
        .map(|(_, button, disabled)| ButtonJson {
            name: button.name.clone(),
            disabled,
        })
        .collect();
    listed.sort_by(|a, b| a.name.cmp(&b.name));
    if let Some(name) = &params.activate {
        let (entity, _, disabled) = buttons
            .iter()
            .find(|(_, button, _)| button.name == *name)
            .ok_or_else(|| MenuError::NoButton(name.clone()))?;
        if disabled {
            return Err(MenuError::Disabled(name.clone()).into());
        }
        commands.trigger(Activate { entity });
    }
    if params.leave {
        if *state.get() != AppState::Session {
            return Err(MenuError::NotInSession.into());
        }
        commands.trigger(LeaveSession);
    }
    to_result(&Answer {
        state: state_name(*state.get()),
        screen: screen.map(|screen| screen_name(*screen.get())),
        phase: phase.map(|phase| phase_name(*phase.get())),
        notice: notice.map(|notice| notice.0.clone()),
        buttons: listed,
    })
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce as _;
    use serde_json::json;

    use super::*;

    /// A title with two buttons, Quit disabled; activations are counted.
    fn app() -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, crate::app_state::plugin))
            .init_resource::<Activated>()
            .add_observer(
                |activate: On<'_, '_, Activate>,
                 buttons: Query<'_, '_, &UiButton>,
                 mut activated: ResMut<'_, Activated>| {
                    if let Ok(button) = buttons.get(activate.entity) {
                        activated.0.push(button.name.clone());
                    }
                },
            );
        app.world_mut().spawn(UiButton {
            name: "solo".to_owned(),
        });
        app.world_mut().spawn((
            UiButton {
                name: "quit".to_owned(),
            },
            InteractionDisabled,
        ));
        app.update();
        app
    }

    #[derive(Resource, Default)]
    struct Activated(Vec<String>);

    fn call(app: &mut App, params: Value) -> BrpResult {
        app.world_mut()
            .run_system_once_with(menu, Some(params))
            .unwrap()
    }

    #[test]
    fn it_lists_the_buttons_and_activates_one_by_name() {
        let mut app = app();
        let answer = call(&mut app, json!({"activate": "solo"})).unwrap();
        assert_eq!(answer["state"], "title");
        assert_eq!(answer["phase"], Value::Null);
        assert_eq!(
            answer["buttons"],
            json!([{"name": "quit", "disabled": true}, {"name": "solo", "disabled": false}])
        );
        assert_eq!(app.world().resource::<Activated>().0, ["solo"]);
    }

    #[test]
    fn fill_types_into_a_field_within_its_bound() {
        let mut app = app();
        let field = app
            .world_mut()
            .spawn((
                UiField { name: "seed" },
                EditableText {
                    max_characters: Some(4),
                    ..EditableText::new("")
                },
            ))
            .id();
        call(&mut app, json!({"fill": {"field": "seed", "text": "1234"}})).unwrap();
        let typed = app
            .world()
            .get::<EditableText>(field)
            .unwrap()
            .value()
            .to_string();
        assert_eq!(typed, "1234");
        for params in [
            json!({"fill": {"field": "seed", "text": "12345"}}),
            json!({"fill": {"field": "name", "text": "x"}}),
            json!({"fill": {"field": "seed"}}),
        ] {
            let error = call(&mut app, params.clone()).unwrap_err();
            assert_eq!(
                error.code,
                bevy_remote::error_codes::INVALID_PARAMS,
                "{params}"
            );
        }
        let kept = app
            .world()
            .get::<EditableText>(field)
            .unwrap()
            .value()
            .to_string();
        assert_eq!(kept, "1234", "a refused fill changes nothing");
    }

    #[test]
    fn a_missing_or_disabled_button_and_a_leave_off_session_are_errors() {
        let mut app = app();
        for params in [
            json!({"activate": "multiplayer"}),
            json!({"activate": "quit"}),
            json!({"leave": true}),
            json!({"press": "solo"}),
        ] {
            let error = call(&mut app, params.clone()).unwrap_err();
            assert_eq!(
                error.code,
                bevy_remote::error_codes::INVALID_PARAMS,
                "{params}"
            );
        }
        assert!(app.world().resource::<Activated>().0.is_empty());
    }
}
