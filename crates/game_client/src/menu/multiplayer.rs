//! The Multiplayer screen (`MenuScreen::Multiplayer`): a server's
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
//! - The worlds hosts announce on the LAN (`net::discovery`) are listed while the
//!   screen is shown; picking one fills the address (the code is still typed).
//!
//! A server that does not answer is retried; the loading screen's Cancel gives up.
//!
//! Where each piece is and how it looks is `assets/ui/menus/multiplayer.ron` (ADR 0079).

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::input::ButtonState;
use bevy::input::keyboard::{KeyCode, KeyboardInput};
use bevy::input_focus::{AutoFocus, FocusCause, FocusedInput, InputFocus};
use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{IoTaskPool, Task};
use bevy::text::{EditableText, EditableTextFilter};
use bevy::ui_widgets::Activate;
use game_protocol::DISCOVERY_PORT;
use lightyear::netcode::ConnectToken;
use lightyear::prelude::Authentication;

use super::MenuScreen;
use super::create::UiField;
use crate::app_state::AppState;
use crate::looks::{
    self, DrawAgain, DrawnAgain, Facts, Item, MenuScroll, MenuValue, Menus, Parts, Widget,
    show_value,
};
use crate::net::connection::{
    ConnectionSettings, ServerConnection, ServerTarget, Transport, authentication,
};
use crate::net::discovery::LanWorlds;
use crate::net::invitation::{InvitationError, device_id, request_token};
use crate::texts::{Said, Texts};
use crate::ui::escape::EscapePresses;
use crate::ui::recall::Step;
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

/// A listed world: picking it fills the address.
#[derive(Component, Clone, Copy)]
struct LanWorldPick(SocketAddr);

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
        .add_systems(
            OnEnter(MenuScreen::Multiplayer),
            (start, open_multiplayer).chain(),
        )
        .add_systems(
            DrawAgain,
            open_multiplayer.run_if(in_state(MenuScreen::Multiplayer)),
        )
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

/// Nothing is joined yet, and the worlds of the network are listened for.
fn start(
    mut commands: Commands<'_, '_>,
    mut joined: ResMut<'_, Joined>,
    defaults: Option<Res<'_, JoinDefaults>>,
) {
    joined.0 = false;
    let port = defaults.map_or(DISCOVERY_PORT, |defaults| defaults.discovery_port);
    commands.insert_resource(LanWorlds::listen(port));
}

fn open_multiplayer(
    mut commands: Commands<'_, '_>,
    defaults: Option<Res<'_, JoinDefaults>>,
    menus: Res<'_, Menus>,
    theme: Res<'_, UiTheme>,
    texts: Res<'_, Texts>,
    server: Option<Res<'_, AssetServer>>,
) {
    let address = defaults
        .as_ref()
        .map_or_else(String::new, |defaults| defaults.address.to_string());
    let parts = Parts {
        menus: &menus,
        theme: &theme,
        texts: &texts,
        server: server.as_deref(),
    };
    // The worlds heard come into the list once the socket listens.
    draw(&mut commands, None, None, &address, parts);
}

/// Builds the screen from its look, or only what the network says of it in `column`. The
/// fields start with `address` and no code.
fn draw(
    commands: &mut Commands<'_, '_>,
    column: Option<Entity>,
    worlds: Option<&LanWorlds>,
    address: &str,
    parts: Parts<'_>,
) {
    let texts = parts.texts;
    let error = worlds.and_then(|worlds| worlds.error.as_ref());
    let heard: Vec<_> = worlds
        .filter(|_| error.is_none())
        .into_iter()
        .flat_map(LanWorlds::worlds)
        .collect();
    let holds = |condition: &str| match condition {
        "lan-error" => error.is_some(),
        "looking" => error.is_none() && heard.is_empty(),
        "worlds" => !heard.is_empty(),
        _ => false,
    };
    let act = |button: &mut EntityCommands<'_>, action: &str, item: Option<&Item>| {
        match action {
            "join" => button.insert(MultiplayerAction::Join),
            "back" => button.insert((MultiplayerAction::Back, EscapePresses::Screen)),
            // A host of another version is not one to pick.
            "lan-world" => {
                let picked = heard.iter().find(|(address, world)| {
                    world.name.is_some() && item.is_some_and(|item| item.id == address.to_string())
                });
                let Some((address, _)) = picked else {
                    return false;
                };
                button.insert(LanWorldPick(**address))
            }
            _ => return false,
        };
        true
    };
    let value = |name: &str| match name {
        // Nothing to say until Join is pressed.
        "error" => Some(String::new()),
        "lan-error" => error.map(|error| texts.say("mossholm.join.cannot_look", &[error])),
        _ => None,
    };
    let items = |name: &str| -> Vec<Item> {
        if name != "worlds" {
            return Vec::new();
        }
        heard
            .iter()
            .map(|(address, world)| Item {
                id: address.to_string(),
                values: vec![match &world.name {
                    // The address first: a name proves nothing, any peer can use any name,
                    // and a name could imitate an address.
                    Some(name) => ("world", format!("{address}  {name}")),
                    None => (
                        "other",
                        texts.say("mossholm.join.other_version", &[&address.ip()]),
                    ),
                }],
                ..Item::default()
            })
            .collect()
    };
    let widget = |entity: &mut EntityCommands<'_>, of: &str, _: Option<&Item>| -> Option<Widget> {
        match of {
            "server-address" => {
                let graphic = EditableTextFilter::new(|c| c.is_ascii_graphic());
                entity.insert((
                    UiField {
                        name: "server-address",
                    },
                    graphic,
                    AutoFocus,
                ));
                Some(Widget::TextField {
                    initial: address.to_owned(),
                    max: ADDRESS_CHARS,
                })
            }
            "access-code" => {
                let digits = EditableTextFilter::new(|c| c.is_ascii_digit());
                entity.insert((
                    UiField {
                        name: "access-code",
                    },
                    digits,
                ));
                Some(Widget::TextField {
                    initial: String::new(),
                    max: CODE_DIGITS,
                })
            }
            _ => None,
        }
    };
    let facts = Facts {
        holds: &holds,
        act: &act,
        value: &value,
        items: &items,
        long: None,
        widget: &widget,
        notice: None,
        status: None,
        focus: false,
        backdrop: parts.theme.backdrop,
    };
    match column {
        Some(column) => looks::refill(commands, column, "multiplayer", parts, facts),
        None => {
            let despawn = (
                DespawnOnExit(MenuScreen::Multiplayer),
                Step("multiplayer"),
                DrawnAgain,
            );
            looks::spawn(commands, "multiplayer", despawn, parts, facts);
        }
    }
}

/// A typed server address: an IP and a port (`192.168.1.20:5000`, `[::1]:5000`), or
/// `localhost` and a port. No name lookup (it would block, and a LAN server has an IP).
pub fn parse_address(text: &str) -> Result<SocketAddr, Said> {
    let text = text.trim();
    let invalid = || Said::with("mossholm.join.bad_address", &[&text]);
    if let Some(port) = text.strip_prefix("localhost:") {
        let port = port.parse::<u16>().map_err(|_| invalid())?;
        return Ok(SocketAddr::from((Ipv4Addr::LOCALHOST, port)));
    }
    text.parse::<SocketAddr>().map_err(|_| invalid())
}

/// A typed access code: empty (`None`, a dedicated server), or the host's six digits.
pub fn parse_code(text: &str) -> Result<Option<u32>, Said> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    if text.len() != CODE_DIGITS || !text.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Said::text("mossholm.join.bad_code"));
    }
    text.parse::<u32>()
        .map(Some)
        .map_err(|_| Said::text("mossholm.join.bad_code"))
}

/// What Join reads and starts.
#[derive(SystemParam)]
struct JoinContext<'w, 's> {
    joined: ResMut<'w, Joined>,
    in_flight: Res<'w, InvitationInFlight>,
    fields: Query<'w, 's, (&'static UiField, &'static EditableText)>,
    values: Query<'w, 's, (&'static MenuValue, &'static mut Text)>,
    defaults: Option<Res<'w, JoinDefaults>>,
    settings: Option<Res<'w, ConnectionSettings>>,
    next: ResMut<'w, NextState<AppState>>,
    texts: Res<'w, Texts>,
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

    fn say(&mut self, said: &Said) {
        let line = said.word(&self.texts);
        show_value(&mut self.values, "error", &line);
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
            return self.say(&Said::text("mossholm.join.no_folder"));
        };
        let timeout = Duration::from_millis(self.settings.as_ref().map_or(
            ConnectionSettings::default().invitation_timeout_ms,
            |settings| settings.invitation_timeout_ms,
        ));
        if self.in_flight.0.swap(true, Ordering::AcqRel) {
            return self.say(&Said::text("mossholm.join.still_waiting"));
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
        self.say(&Said::text("mossholm.join.asking"));
    }

    fn join_dedicated(&mut self, address: SocketAddr) {
        if !CAN_JOIN {
            return self.say(&Said::text("mossholm.join.needs_code"));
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
            Err(error) => self.say(&format!("{error:#}").into()),
        }
    }
}

/// The LAN host answered: connect with its token, or say why not (Join works again).
fn follow_invitation(
    mut pending: ResMut<'_, PendingInvitation>,
    mut joined: ResMut<'_, Joined>,
    mut values: Query<'_, '_, (&MenuValue, &mut Text)>,
    mut next: ResMut<'_, NextState<AppState>>,
    texts: Res<'_, Texts>,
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
            show_value(&mut values, "error", &error.said().word(&texts));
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

/// The list changed, or its column is new.
fn lan_list_stale(
    worlds: Option<Res<'_, LanWorlds>>,
    new: Query<'_, '_, (), Added<MenuScroll>>,
) -> bool {
    worlds.is_some_and(|worlds| worlds.is_changed()) || !new.is_empty()
}

/// Rebuilds what the network says: a button per world (its name and address), a line for a
/// host of another version, or what is going on.
fn show_lan_worlds(
    columns: Query<'_, '_, Entity, With<MenuScroll>>,
    worlds: Option<Res<'_, LanWorlds>>,
    menus: Res<'_, Menus>,
    theme: Res<'_, UiTheme>,
    texts: Res<'_, Texts>,
    server: Option<Res<'_, AssetServer>>,
    mut commands: Commands<'_, '_>,
) {
    let (Ok(column), Some(worlds)) = (columns.single(), worlds) else {
        return;
    };
    let parts = Parts {
        menus: &menus,
        theme: &theme,
        texts: &texts,
        server: server.as_deref(),
    };
    // Only the column is built again: the fields keep what is typed.
    draw(&mut commands, Some(column), Some(&worlds), "", parts);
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
