//! The Multiplayer screen (`MenuScreen::Multiplayer`, steps M0-9 and LAN-2c): a server's
//! address (prefilled from `client.ron`'s `connect_addr`, [`JoinDefaults`]), an access code,
//! and Join, which starts a session over UDP; Back.
//!
//! - With a code: a world a player opened to LAN (the address and code its pause menu shows).
//!   Join asks the host's token service for a connect token naming this device
//!   (`net::invitation`, a task on the `IoTaskPool`: blocking TCP, bounded by
//!   `invitation_timeout_ms`), then connects with it. Any build.
//! - Without: a dedicated server, which needs the dev key, so only the `dev` feature until the
//!   X1 security gate (ADR 0003, INV-20); otherwise the screen asks for a code.
//!
//! - The worlds hosts announce on the LAN (`net::discovery`, step LAN-3c) are listed while the
//!   screen is shown; picking one fills the address (the code is still typed).
//!
//! A server that does not answer is retried; the loading screen's Cancel gives up.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::input::ButtonState;
use bevy::input::keyboard::{KeyCode, KeyboardInput};
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::input_focus::{AutoFocus, FocusCause, FocusedInput, InputFocus};
use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{IoTaskPool, Task};
use bevy::text::{EditableText, EditableTextFilter, TextCursorStyle};
use bevy::ui_widgets::{Activate, TextInput};
use game_protocol::DISCOVERY_PORT;
use lightyear::netcode::ConnectToken;
use lightyear::prelude::Authentication;

use super::MenuScreen;
use super::create::UiField;
use super::escape::EscapePresses;
use super::title::{screen_root, text};
use crate::app_state::AppState;
use crate::net::connection::{
    ConnectionSettings, ServerConnection, ServerTarget, Transport, authentication,
};
use crate::net::discovery::LanWorlds;
use crate::net::invitation::{InvitationError, device_id, request_token};
use crate::ui::button::{button, wide_button};
use crate::ui::scroll::spawn_list;
use crate::ui::theme::UiTheme;

/// Longest address typed (an IPv6 address with its port is under 50).
const ADDRESS_CHARS: usize = 64;
/// The access code's digits.
const CODE_DIGITS: usize = 6;

/// Whether this build can join a dedicated server (no code): only the `dev` feature makes a
/// connect token from the dev key. Joining a LAN world with its code works in every build.
pub const CAN_JOIN: bool = cfg!(feature = "dev");

/// What Join starts from: `client.ron`'s `connect_addr`, `VOXEL_CLIENT_ID` and the player's
/// data folder, which holds this device's id (inserted by `build_app`).
#[derive(Resource, Clone, Debug)]
pub struct JoinDefaults {
    pub address: SocketAddr,
    pub client_id: Option<u64>,
    /// Where `net::invitation::DEVICE_FILE` is (`settings::data_dir()`); `None`: no home
    /// folder, no LAN join.
    pub device_folder: Option<PathBuf>,
    /// The port LAN discovery listens on (`game_protocol::DISCOVERY_PORT`; tests: 0).
    pub discovery_port: u16,
}

/// The list of worlds heard on the LAN.
#[derive(Component)]
struct LanWorldRows;

/// A listed world: picking it fills the address.
#[derive(Component, Clone, Copy)]
struct LanWorldPick(SocketAddr);

/// The line under the fields saying what Join is doing, or why it did nothing.
#[derive(Component)]
struct JoinError;

/// Whether this visit already joined, or is asking a host: written at once (the state changes
/// the next frame, the task answers later).
#[derive(Resource, Default)]
struct Joined(bool);

/// Whether a request to a LAN host is still running, whatever screen is shown: its task
/// does blocking I/O on the `IoTaskPool` and leaving the screen does not stop it (no await
/// point), so Join, Back, Join... must not pile requests up on that pool.
#[derive(Resource, Default)]
struct InvitationInFlight(Arc<AtomicBool>);

/// Lowers the flag when the request ends, or when its task is dropped before it ran.
struct InFlightGuard(Arc<AtomicBool>);

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// A token asked from a LAN host, and where to connect with it.
#[derive(Resource)]
struct PendingInvitation {
    task: Task<Result<ConnectToken, InvitationError>>,
    address: SocketAddr,
}

#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
enum MultiplayerAction {
    Join,
    Back,
}

pub fn plugin(app: &mut App) {
    app.init_resource::<Joined>()
        .init_resource::<InvitationInFlight>()
        .add_systems(OnEnter(MenuScreen::Multiplayer), open_multiplayer)
        .add_systems(
            OnExit(MenuScreen::Multiplayer),
            (forget_invitation, stop_listening),
        )
        .add_systems(
            Update,
            (
                follow_invitation
                    .run_if(resource_exists::<PendingInvitation>)
                    .in_set(crate::schedule::ClientSet::Session)
                    // Both may name the next state, never in one frame: an invitation is
                    // forgotten when its screen closes, long before a session is left.
                    .after(crate::session::finish_leaving),
                (
                    listen_for_worlds
                        .run_if(resource_exists::<LanWorlds>)
                        .in_set(crate::schedule::ClientSet::Session),
                    show_lan_worlds
                        .run_if(in_state(MenuScreen::Multiplayer))
                        .run_if(lan_list_stale)
                        .in_set(crate::schedule::ClientSet::Ui),
                ),
            ),
        )
        .add_observer(on_activate)
        .add_observer(pick_lan_world)
        .add_observer(join_on_enter);
}

/// A text field of this screen.
fn field(
    theme: &UiTheme,
    name: &'static str,
    value: &str,
    max: usize,
    filter: fn(char) -> bool,
) -> impl Bundle {
    (
        Node {
            width: px(theme.button_width * 1.6),
            border: UiRect::all(px(theme.button_border)),
            padding: UiRect::all(px(theme.gap * 0.6)),
            border_radius: BorderRadius::all(px(theme.button_radius * 0.5)),
            ..default()
        },
        UiField { name },
        TextInput,
        // Clickable into: `PointerFocusPlugin` gives a click's focus only to a `TabIndex`
        // entity, else the click clears the focus (Bevy 0.20.1).
        TabIndex(0),
        EditableText {
            max_characters: Some(max),
            ..EditableText::new(value)
        },
        EditableTextFilter::new(filter),
        TextCursorStyle::default(),
        TextFont {
            font_size: FontSize::Px(theme.button_font_size),
            ..default()
        },
        TextColor(theme.text),
        BackgroundColor(theme.field),
        BorderColor::all(theme.button_border_color),
    )
}

fn open_multiplayer(
    mut commands: Commands<'_, '_>,
    mut joined: ResMut<'_, Joined>,
    defaults: Option<Res<'_, JoinDefaults>>,
    theme: Res<'_, UiTheme>,
) {
    joined.0 = false;
    let theme = theme.clone();
    let address = defaults
        .as_ref()
        .map_or_else(String::new, |defaults| defaults.address.to_string());
    let port = defaults.map_or(DISCOVERY_PORT, |defaults| defaults.discovery_port);
    commands.insert_resource(LanWorlds::listen(port));
    commands
        .spawn(screen_root(&theme, MenuScreen::Multiplayer))
        .with_children(|screen| {
            screen.spawn(text("Multiplayer", theme.title_font_size * 0.6, theme.text));
            screen.spawn(text(
                "Worlds on your network (check the address against the one the host shows)",
                theme.notice_font_size,
                theme.text,
            ));
            let rows = Node {
                align_items: AlignItems::Center,
                row_gap: px(theme.gap * 0.4),
                ..default()
            };
            spawn_list(screen, LanWorldRows, rows, &theme);
            screen.spawn(text(
                "Server address (IP and port)",
                theme.notice_font_size,
                theme.text,
            ));
            screen.spawn((
                field(&theme, "server-address", &address, ADDRESS_CHARS, |c| {
                    c.is_ascii_graphic()
                }),
                AutoFocus,
            ));
            screen.spawn(text(
                "Access code (a world opened to LAN shows it in its pause menu)",
                theme.notice_font_size,
                theme.text,
            ));
            screen.spawn(field(&theme, "access-code", "", CODE_DIGITS, |c| {
                c.is_ascii_digit()
            }));
            screen.spawn((
                text(String::new(), theme.notice_font_size, theme.notice_text),
                TextLayout::justify(Justify::Center),
                Node {
                    max_width: px(theme.button_width * 2.5),
                    ..default()
                },
                JoinError,
            ));
            screen.spawn((button("join", "Join", &theme), MultiplayerAction::Join));
            screen.spawn((
                button("back", "Back", &theme),
                MultiplayerAction::Back,
                EscapePresses::Screen,
            ));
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

/// A typed access code: empty (`None`, a dedicated server), or the host's six digits.
pub fn parse_code(text: &str) -> Result<Option<u32>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    if text.len() != CODE_DIGITS || !text.bytes().all(|b| b.is_ascii_digit()) {
        return Err("the access code is the six digits the host's pause menu shows".to_owned());
    }
    text.parse::<u32>()
        .map(Some)
        .map_err(|_| "the access code is six digits".to_owned())
}

/// What Join reads and starts.
#[derive(SystemParam)]
struct JoinContext<'w, 's> {
    joined: ResMut<'w, Joined>,
    in_flight: Res<'w, InvitationInFlight>,
    fields: Query<'w, 's, (&'static UiField, &'static EditableText)>,
    errors: Query<'w, 's, &'static mut Text, With<JoinError>>,
    defaults: Option<Res<'w, JoinDefaults>>,
    settings: Option<Res<'w, ConnectionSettings>>,
    next: ResMut<'w, NextState<AppState>>,
    commands: Commands<'w, 's>,
}

impl JoinContext<'_, '_> {
    fn typed(&self, name: &str) -> String {
        self.fields
            .iter()
            .find(|(field, _)| field.name == name)
            .map(|(_, text)| text.value().to_string())
            .unwrap_or_default()
    }

    fn say(&mut self, line: &str) {
        for mut error in self.errors.iter_mut() {
            if error.0 != line {
                line.clone_into(&mut error.0);
            }
        }
    }

    /// Joins the typed address (a session over UDP), asks the LAN host first when a code is
    /// typed, or says why not.
    fn join(&mut self) {
        if self.joined.0 {
            return;
        }
        let parsed = parse_address(&self.typed("server-address"))
            .and_then(|address| parse_code(&self.typed("access-code")).map(|code| (address, code)));
        let (address, code) = match parsed {
            Ok(parsed) => parsed,
            Err(reason) => return self.say(&reason),
        };
        match code {
            Some(code) => self.ask_host(address, code),
            None => self.join_dedicated(address),
        }
    }

    fn ask_host(&mut self, address: SocketAddr, code: u32) {
        let Some(folder) = self.defaults.as_ref().and_then(|d| d.device_folder.clone()) else {
            return self.say("this computer has no data folder to keep this device's id in");
        };
        let timeout = Duration::from_millis(self.settings.as_ref().map_or(
            ConnectionSettings::default().invitation_timeout_ms,
            |settings| settings.invitation_timeout_ms,
        ));
        if self.in_flight.0.swap(true, Ordering::AcqRel) {
            return self.say("Still waiting for the previous host's answer: try again shortly.");
        }
        let guard = InFlightGuard(Arc::clone(&self.in_flight.0));
        self.joined.0 = true;
        let task = IoTaskPool::get().spawn(async move {
            let _guard = guard;
            let device = device_id(&folder)?;
            request_token(address, code, device, timeout)
        });
        self.commands
            .insert_resource(PendingInvitation { task, address });
        self.say("Asking the host for an invitation...");
    }

    fn join_dedicated(&mut self, address: SocketAddr) {
        if !CAN_JOIN {
            return self.say(
                "Type the access code of a world opened to LAN. This version of the game cannot \
                 join a dedicated server yet.",
            );
        }
        let target = ServerTarget::new(address, self.defaults.as_ref().and_then(|d| d.client_id));
        match authentication(&target) {
            Ok(auth) => {
                self.joined.0 = true;
                self.commands.insert_resource(ServerConnection {
                    auth,
                    transport: Transport::Udp(target.server),
                });
                self.next.set_if_different(AppState::Session);
            }
            Err(error) => self.say(&format!("{error:#}")),
        }
    }
}

/// The LAN host answered: connect with its token, or say why not (Join works again).
fn follow_invitation(
    mut pending: ResMut<'_, PendingInvitation>,
    mut joined: ResMut<'_, Joined>,
    mut errors: Query<'_, '_, &mut Text, With<JoinError>>,
    mut next: ResMut<'_, NextState<AppState>>,
    mut commands: Commands<'_, '_>,
) {
    let Some(answer) = check_ready(&mut pending.task) else {
        return;
    };
    commands.remove_resource::<PendingInvitation>();
    match answer {
        Ok(token) => {
            commands.insert_resource(ServerConnection {
                auth: Authentication::Token(token),
                transport: Transport::Udp(pending.address),
            });
            next.set_if_different(AppState::Session);
        }
        Err(error) => {
            joined.0 = false;
            for mut line in &mut errors {
                line.0 = error.to_string();
            }
        }
    }
}

/// Leaving the screen gives a pending request up.
fn forget_invitation(mut commands: Commands<'_, '_>) {
    commands.remove_resource::<PendingInvitation>();
}

/// Leaving the screen closes the discovery socket.
fn stop_listening(mut commands: Commands<'_, '_>) {
    commands.remove_resource::<LanWorlds>();
}

/// Reads the announcements that arrived and forgets the silent worlds; marks the list changed
/// only when it did (the rows are rebuilt then, never every frame).
fn listen_for_worlds(
    mut worlds: ResMut<'_, LanWorlds>,
    time: Res<'_, Time<Real>>,
    settings: Option<Res<'_, ConnectionSettings>>,
) {
    let expiry = Duration::from_millis(settings.as_ref().map_or(
        ConnectionSettings::default().lan_world_expiry_ms,
        |settings| settings.lan_world_expiry_ms,
    ));
    let now = time.elapsed();
    let quiet = worlds.bypass_change_detection();
    quiet.poll(now, expiry);
    if quiet.take_change(now) {
        worlds.set_changed();
    }
}

/// The list changed, or its node is new.
fn lan_list_stale(
    worlds: Option<Res<'_, LanWorlds>>,
    new: Query<'_, '_, (), Added<LanWorldRows>>,
) -> bool {
    worlds.is_some_and(|worlds| worlds.is_changed()) || !new.is_empty()
}

/// Rebuilds the rows of the worlds heard: a button per world (its name and address), a line
/// for a host of another version, or what is going on.
fn show_lan_worlds(
    rows: Query<'_, '_, Entity, With<LanWorldRows>>,
    worlds: Option<Res<'_, LanWorlds>>,
    theme: Res<'_, UiTheme>,
    mut commands: Commands<'_, '_>,
) {
    let (Ok(rows), Some(worlds)) = (rows.single(), worlds) else {
        return;
    };
    let theme = theme.clone();
    commands.entity(rows).despawn_children();
    commands.entity(rows).with_children(|rows| {
        if let Some(error) = &worlds.error {
            rows.spawn(text(
                format!("Cannot look for worlds on your network: {error}"),
                theme.notice_font_size,
                theme.notice_text,
            ));
            return;
        }
        let mut any = false;
        for (address, world) in worlds.worlds() {
            any = true;
            match &world.name {
                Some(name) => {
                    rows.spawn((
                        wide_button(
                            format!("lan-world:{address}"),
                            // The address first: a name proves nothing, any peer can use
                            // any name, and a name could imitate an address.
                            format!("{address}  {name}"),
                            &theme,
                        ),
                        LanWorldPick(*address),
                    ));
                }
                None => {
                    rows.spawn(text(
                        format!("A world of another version of the game at {}", address.ip()),
                        theme.notice_font_size,
                        theme.notice_text,
                    ));
                }
            }
        }
        if !any {
            rows.spawn(text(
                "Looking for worlds on your network. If none shows (a firewall may block \
                 the game), type the address the host shows.",
                theme.notice_font_size,
                theme.text,
            ));
        }
    });
}

/// A listed world picked: its address in the field, the keyboard on the code.
fn pick_lan_world(
    activate: On<'_, '_, Activate>,
    picks: Query<'_, '_, &LanWorldPick>,
    mut fields: Query<'_, '_, (Entity, &UiField, &mut EditableText)>,
    focus: Option<ResMut<'_, InputFocus>>,
) {
    let Ok(LanWorldPick(address)) = picks.get(activate.entity) else {
        return;
    };
    let mut code_field = None;
    for (entity, field, mut text) in &mut fields {
        match field.name {
            "server-address" => text.editor.set_text(&address.to_string()),
            "access-code" => code_field = Some(entity),
            _ => {}
        }
    }
    if let (Some(mut focus), Some(code)) = (focus, code_field) {
        focus.set(code, FocusCause::Navigated);
    }
}

fn on_activate(
    activate: On<'_, '_, Activate>,
    actions: Query<'_, '_, &MultiplayerAction>,
    screen: Option<Res<'_, State<MenuScreen>>>,
    mut next_screen: ResMut<'_, NextState<MenuScreen>>,
    mut join: JoinContext<'_, '_>,
) {
    let Ok(action) = actions.get(activate.entity) else {
        return;
    };
    if screen.is_none_or(|screen| *screen.get() != MenuScreen::Multiplayer) {
        return;
    }
    match action {
        MultiplayerAction::Join => join.join(),
        MultiplayerAction::Back => next_screen.set_if_different(MenuScreen::Main),
    }
}

/// Enter in a field joins (a one-line `TextInput` lets Enter through).
fn join_on_enter(
    input: On<'_, '_, FocusedInput<KeyboardInput>>,
    screen: Option<Res<'_, State<MenuScreen>>>,
    mut join: JoinContext<'_, '_>,
) {
    let key = &input.input;
    if input.event_target() != input.focused_entity
        || !join.fields.contains(input.focused_entity)
        || !matches!(key.key_code, KeyCode::Enter | KeyCode::NumpadEnter)
        || key.state != ButtonState::Pressed
        || key.repeat
        || screen.is_none_or(|screen| *screen.get() != MenuScreen::Multiplayer)
    {
        return;
    }
    join.join();
}

#[cfg(test)]
mod tests;
