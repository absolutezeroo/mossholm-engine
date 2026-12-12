//! The Multiplayer screen (`MenuScreen::Multiplayer`, step M0-9): a server's address
//! (prefilled from `client.ron`'s `connect_addr`, [`JoinDefaults`]) and Join, which starts a
//! session over UDP; Back. Network play needs a connect token, which only the `dev` feature
//! can make until the X1 security gate (ADR 0003, INV-20): without it Join is disabled and the
//! screen says why. A server that does not answer is retried; the loading screen's Cancel
//! gives up.

use std::net::{Ipv4Addr, SocketAddr};

use bevy::input::ButtonState;
use bevy::input::keyboard::{KeyCode, KeyboardInput};
use bevy::input_focus::{AutoFocus, FocusedInput};
use bevy::prelude::*;
use bevy::text::{EditableText, EditableTextFilter, TextCursorStyle};
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{Activate, TextInput};

use super::MenuScreen;
use super::create::UiField;
use super::title::{screen_root, text};
use crate::app_state::AppState;
use crate::net::connection::{ServerConnection, ServerTarget, Transport, authentication};
use crate::ui::button::button;
use crate::ui::theme::UiTheme;

/// Longest address typed (an IPv6 address with its port is under 50).
const ADDRESS_CHARS: usize = 64;

/// Whether this build can join a server: only the `dev` feature makes a connect token.
pub const CAN_JOIN: bool = cfg!(feature = "dev");

/// What Join starts from: `client.ron`'s `connect_addr` and `VOXEL_CLIENT_ID` (inserted by
/// `build_app`).
#[derive(Resource, Clone, Copy, Debug)]
pub struct JoinDefaults {
    pub address: SocketAddr,
    pub client_id: Option<u64>,
}

/// The line under the field saying why Join did nothing.
#[derive(Component)]
struct JoinError;

/// Whether this visit already joined: written at once (the state changes the next frame).
#[derive(Resource, Default)]
struct Joined(bool);

#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
enum MultiplayerAction {
    Join,
    Back,
}

pub fn plugin(app: &mut App) {
    app.init_resource::<Joined>()
        .add_systems(OnEnter(MenuScreen::Multiplayer), open_multiplayer)
        .add_observer(on_activate)
        .add_observer(join_on_enter);
}

fn open_multiplayer(
    mut commands: Commands<'_, '_>,
    mut joined: ResMut<'_, Joined>,
    defaults: Option<Res<'_, JoinDefaults>>,
    theme: Res<'_, UiTheme>,
) {
    joined.0 = false;
    let theme = theme.clone();
    let address = defaults.map_or_else(String::new, |defaults| defaults.address.to_string());
    commands
        .spawn(screen_root(&theme, MenuScreen::Multiplayer))
        .with_children(|screen| {
            screen.spawn(text("Multiplayer", theme.title_font_size * 0.6, theme.text));
            screen.spawn(text(
                "Server address (IP and port)",
                theme.notice_font_size,
                theme.text,
            ));
            screen.spawn((
                Node {
                    width: px(theme.button_width * 1.6),
                    border: UiRect::all(px(theme.button_border)),
                    padding: UiRect::all(px(theme.gap * 0.6)),
                    border_radius: BorderRadius::all(px(theme.button_radius * 0.5)),
                    ..default()
                },
                UiField {
                    name: "server-address",
                },
                TextInput,
                EditableText {
                    max_characters: Some(ADDRESS_CHARS),
                    ..EditableText::new(&address)
                },
                EditableTextFilter::new(|c| c.is_ascii_graphic()),
                TextCursorStyle::default(),
                TextFont {
                    font_size: FontSize::Px(theme.button_font_size),
                    ..default()
                },
                TextColor(theme.text),
                BackgroundColor(theme.field),
                BorderColor::all(theme.button_border_color),
                AutoFocus,
            ));
            let reason = if CAN_JOIN {
                String::new()
            } else {
                "This build cannot join a server: network play needs a development build \
                 (`--features dev`) until connect tokens exist."
                    .to_owned()
            };
            screen.spawn((
                text(reason, theme.notice_font_size, theme.notice_text),
                TextLayout::justify(Justify::Center),
                Node {
                    max_width: px(theme.button_width * 2.5),
                    ..default()
                },
                JoinError,
            ));
            let mut join = screen.spawn((button("join", "Join", &theme), MultiplayerAction::Join));
            if !CAN_JOIN {
                join.insert(InteractionDisabled);
            }
            screen.spawn((button("back", "Back", &theme), MultiplayerAction::Back));
        });
}

/// A typed server address: an IP and a port (`192.168.1.20:5000`, `[::1]:5000`), or
/// `localhost` and a port. No name lookup (it would block, and a LAN server has an IP).
pub fn parse_address(text: &str) -> Result<SocketAddr, String> {
    let text = text.trim();
    let invalid = || format!("`{text}`: an address is an IP and a port, such as 192.168.1.20:5000");
    if let Some(port) = text.strip_prefix("localhost:") {
        let port = port.parse::<u16>().map_err(|_| invalid())?;
        return Ok(SocketAddr::from((Ipv4Addr::LOCALHOST, port)));
    }
    text.parse::<SocketAddr>().map_err(|_| invalid())
}

/// Joins the typed address (a session over UDP), or says why not.
fn join(
    joined: &mut Joined,
    fields: &Query<'_, '_, (&UiField, &EditableText)>,
    errors: &mut Query<'_, '_, &mut Text, With<JoinError>>,
    defaults: Option<&JoinDefaults>,
    next: &mut NextState<AppState>,
    commands: &mut Commands<'_, '_>,
) {
    if joined.0 {
        return;
    }
    let typed = fields
        .iter()
        .find(|(field, _)| field.name == "server-address")
        .map(|(_, text)| text.value().to_string())
        .unwrap_or_default();
    let target = parse_address(&typed)
        .map(|address| ServerTarget::new(address, defaults.and_then(|d| d.client_id)));
    let started = target.and_then(|target| {
        authentication(&target)
            .map(|auth| (auth, target.server))
            .map_err(|error| format!("{error:#}"))
    });
    match started {
        Ok((auth, server)) => {
            joined.0 = true;
            commands.insert_resource(ServerConnection {
                auth,
                transport: Transport::Udp(server),
            });
            next.set_if_different(AppState::Session);
        }
        Err(reason) => {
            for mut error in errors {
                error.0.clone_from(&reason);
            }
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "an observer's system parameters: each is a separate resource or query"
)]
fn on_activate(
    activate: On<'_, '_, Activate>,
    actions: Query<'_, '_, (&MultiplayerAction, Has<InteractionDisabled>)>,
    screen: Option<Res<'_, State<MenuScreen>>>,
    fields: Query<'_, '_, (&UiField, &EditableText)>,
    mut errors: Query<'_, '_, &mut Text, With<JoinError>>,
    mut joined: ResMut<'_, Joined>,
    defaults: Option<Res<'_, JoinDefaults>>,
    mut next_app: ResMut<'_, NextState<AppState>>,
    mut next_screen: ResMut<'_, NextState<MenuScreen>>,
    mut commands: Commands<'_, '_>,
) {
    let Ok((action, disabled)) = actions.get(activate.entity) else {
        return;
    };
    if disabled || screen.is_none_or(|screen| *screen.get() != MenuScreen::Multiplayer) {
        return;
    }
    match action {
        MultiplayerAction::Join => join(
            &mut joined,
            &fields,
            &mut errors,
            defaults.as_deref(),
            &mut next_app,
            &mut commands,
        ),
        MultiplayerAction::Back => next_screen.set_if_different(MenuScreen::Main),
    }
}

/// Enter in the address field joins (a one-line `TextInput` lets Enter through).
#[expect(
    clippy::too_many_arguments,
    reason = "an observer's system parameters: each is a separate resource or query"
)]
fn join_on_enter(
    input: On<'_, '_, FocusedInput<KeyboardInput>>,
    screen: Option<Res<'_, State<MenuScreen>>>,
    fields: Query<'_, '_, (&UiField, &EditableText)>,
    mut errors: Query<'_, '_, &mut Text, With<JoinError>>,
    mut joined: ResMut<'_, Joined>,
    defaults: Option<Res<'_, JoinDefaults>>,
    mut next_app: ResMut<'_, NextState<AppState>>,
    mut commands: Commands<'_, '_>,
) {
    let key = &input.input;
    if !CAN_JOIN
        || input.event_target() != input.focused_entity
        || !fields.contains(input.focused_entity)
        || key.key_code != KeyCode::Enter
        || key.state != ButtonState::Pressed
        || key.repeat
        || screen.is_none_or(|screen| *screen.get() != MenuScreen::Multiplayer)
    {
        return;
    }
    join(
        &mut joined,
        &fields,
        &mut errors,
        defaults.as_deref(),
        &mut next_app,
        &mut commands,
    );
}

#[cfg(test)]
mod tests;
