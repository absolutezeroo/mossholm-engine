//! The console headless, through the real input path (`docs/PITFALLS.md` section 6): Bevy's
//! `InputPlugin` (`ButtonInput` from `KeyboardInput`), the focus dispatch
//! (`InputDispatchPlugin`), the text widget's own key handler (`TextInputPlugin`) and a real
//! primary window (a `FocusedInput` bubbles up to it and stops there; a fake one would loop).
//! Keys are written as `KeyboardInput` messages with the physical key, the logical key and
//! the text a press types, as winit sends them.
//!
//! What the widget types is asserted on `EditableText::pending_edits`, as Bevy's own tests do:
//! the edits are applied by `bevy_text`'s `apply_text_edits` (`TextPlugin`, which needs fonts
//! and assets), absent here. Where a test needs the field to hold a text, it sets it as that
//! system would ([`set_field`]); the typing itself is proven by the tests that type.
//!
//! Then the pure parts: the English text of replies and failures, the mark of a failing part,
//! the line made ready to send, the history.

mod line;
mod log;
mod opening;

use bevy::ecs::system::RunSystemOnce;
use bevy::input::InputPlugin;
use bevy::input::keyboard::NativeKeyCode;
use bevy::input_focus::{InputDispatchPlugin, InputFocusPlugin};
use bevy::picking::events::{PointerRelease, PointerState};
use bevy::ui::UiScale;
use bevy::ui_widgets::TextInputPlugin;
use bevy::window::{Ime, PrimaryWindow, Window};

use crate::debug_options::DebugSettings;

use super::*;
use crate::AppState;
use crate::debug_options::DebugAction;
use crate::menu::Pause;
use crate::player::input_gate::player_controls_active;

/// The primary window the key events come from.
#[derive(Resource)]
struct TestWindow(Entity);

/// The requests the console wrote, in order.
#[derive(Resource, Default)]
struct Sent(Vec<CommandRequest>);

fn record_requests(
    mut requests: MessageReader<'_, '_, CommandRequest>,
    mut sent: ResMut<'_, Sent>,
) {
    sent.0.extend(requests.read().cloned());
}

/// The console in game, headless, with the pause menu and the F3 chord reader of the real
/// client, and the requests recorded.
fn console_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        InputPlugin,
        InputFocusPlugin,
        InputDispatchPlugin,
        TextInputPlugin,
    ))
    .add_plugins((
        crate::app_state::plugin,
        crate::session::plugin,
        crate::ui::theme::plugin,
        crate::menu::plugin,
        crate::lan::plugin,
        crate::debug_options::chord::plugin,
        plugin,
    ))
    // The net plugin's in the real app.
    .add_sub_state::<ClientPhase>()
    // The debug plugin's.
    .add_message::<DebugAction>()
    .init_resource::<DebugSettings>()
    // Read by `TextInputPlugin`'s systems (IME, autoscroll, select all); the windowed app's
    // window, UI and picking plugins provide them.
    .init_resource::<UiScale>()
    .init_resource::<PointerState>()
    .add_message::<Ime>()
    .add_message::<PointerRelease>()
    .init_resource::<Sent>()
    .add_systems(Last, record_requests);
    let window = app
        .world_mut()
        .spawn((Window::default(), PrimaryWindow))
        .id();
    app.insert_resource(TestWindow(window));
    app.update();
    app.world_mut()
        .resource_mut::<NextState<AppState>>()
        .set(AppState::Session);
    app.update();
    app.world_mut()
        .resource_mut::<NextState<ClientPhase>>()
        .set(ClientPhase::InGame);
    // The loading screen goes: Escape is no longer its Cancel.
    app.world_mut().spawn(crate::player::control::LocalPlayer);
    app.update();
    assert_eq!(console(&app), Some(Console::Closed));
    app
}

fn console(app: &App) -> Option<Console> {
    app.world()
        .get_resource::<State<Console>>()
        .map(|console| *console.get())
}

fn pause(app: &App) -> Option<Pause> {
    app.world()
        .get_resource::<State<Pause>>()
        .map(|pause| *pause.get())
}

/// Writes one key event, read at the next update.
fn key_event(
    app: &mut App,
    key_code: KeyCode,
    logical_key: Key,
    text: Option<&str>,
    state: ButtonState,
    repeat: bool,
) {
    let window = app.world().resource::<TestWindow>().0;
    app.world_mut().write_message(KeyboardInput {
        key_code,
        logical_key,
        state,
        text: text.map(Into::into),
        repeat,
        window,
    });
}

fn press(app: &mut App, key_code: KeyCode, logical_key: Key, text: Option<&str>) {
    key_event(
        app,
        key_code,
        logical_key,
        text,
        ButtonState::Pressed,
        false,
    );
    app.update();
}

fn release(app: &mut App, key_code: KeyCode, logical_key: Key) {
    key_event(
        app,
        key_code,
        logical_key,
        None,
        ButtonState::Released,
        false,
    );
    app.update();
}

/// A press, then a release, one frame each.
fn tap(app: &mut App, key_code: KeyCode, logical_key: Key, text: Option<&str>) {
    press(app, key_code, logical_key.clone(), text);
    release(app, key_code, logical_key);
}

fn character(c: &str) -> Key {
    Key::Character(c.into())
}

fn open(app: &mut App) {
    tap(app, KeyCode::KeyT, character("t"), Some("t"));
    assert_eq!(console(app), Some(Console::Open));
}

fn enter(app: &mut App) {
    tap(app, KeyCode::Enter, Key::Enter, None);
}

fn escape(app: &mut App) {
    tap(app, KeyCode::Escape, Key::Escape, None);
}

/// The physical key of a letter or digit (others: unidentified, as winit reports them).
fn key_code_of(c: char) -> KeyCode {
    const LETTERS: [KeyCode; 26] = [
        KeyCode::KeyA,
        KeyCode::KeyB,
        KeyCode::KeyC,
        KeyCode::KeyD,
        KeyCode::KeyE,
        KeyCode::KeyF,
        KeyCode::KeyG,
        KeyCode::KeyH,
        KeyCode::KeyI,
        KeyCode::KeyJ,
        KeyCode::KeyK,
        KeyCode::KeyL,
        KeyCode::KeyM,
        KeyCode::KeyN,
        KeyCode::KeyO,
        KeyCode::KeyP,
        KeyCode::KeyQ,
        KeyCode::KeyR,
        KeyCode::KeyS,
        KeyCode::KeyT,
        KeyCode::KeyU,
        KeyCode::KeyV,
        KeyCode::KeyW,
        KeyCode::KeyX,
        KeyCode::KeyY,
        KeyCode::KeyZ,
    ];
    const DIGITS: [KeyCode; 10] = [
        KeyCode::Digit0,
        KeyCode::Digit1,
        KeyCode::Digit2,
        KeyCode::Digit3,
        KeyCode::Digit4,
        KeyCode::Digit5,
        KeyCode::Digit6,
        KeyCode::Digit7,
        KeyCode::Digit8,
        KeyCode::Digit9,
    ];
    match c {
        'a'..='z' => LETTERS[usize::from(c as u8 - b'a')],
        '0'..='9' => DIGITS[usize::from(c as u8 - b'0')],
        ' ' => KeyCode::Space,
        _ => KeyCode::Unidentified(NativeKeyCode::Unidentified),
    }
}

/// Types `text` in one frame, a press and a release per character (letters, digits, spaces).
fn type_text(app: &mut App, text: &str) {
    for c in text.chars() {
        let typed = c.to_string();
        let logical = if c == ' ' {
            Key::Space
        } else {
            character(&typed)
        };
        let key_code = key_code_of(c);
        key_event(
            app,
            key_code,
            logical.clone(),
            Some(&typed),
            ButtonState::Pressed,
            false,
        );
        key_event(app, key_code, logical, None, ButtonState::Released, false);
    }
    app.update();
}

fn fields(app: &mut App) -> Vec<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<Entity, With<ConsoleField>>()
        .iter(world)
        .collect()
}

fn field(app: &mut App) -> Entity {
    let fields = fields(app);
    assert_eq!(fields.len(), 1, "one console field");
    fields[0]
}

fn editable(app: &mut App) -> &EditableText {
    let field = field(app);
    app.world().get::<EditableText>(field).unwrap()
}

fn field_text(app: &mut App) -> String {
    editable(app).value().to_string()
}

fn pending(app: &mut App) -> Vec<TextEdit> {
    editable(app).pending_edits.clone()
}

/// The field holding `text`, as `apply_text_edits` leaves it after typing (see the module's
/// doc).
fn set_field(app: &mut App, text: &str) {
    let field = field(app);
    let mut editable = app.world_mut().get_mut::<EditableText>(field).unwrap();
    editable.editor.set_text(text);
    editable.pending_edits.clear();
}

/// Types `text` (as `set_field`) and presses Enter.
fn send(app: &mut App, text: &str) {
    set_field(app, text);
    enter(app);
}

/// The requests written since the last call.
fn sent(app: &mut App) -> Vec<CommandRequest> {
    std::mem::take(&mut app.world_mut().resource_mut::<Sent>().0)
}

fn request(request_id: u32, line: &str) -> CommandRequest {
    CommandRequest {
        request_id,
        line: CommandLine::new(line).unwrap(),
    }
}

fn reply(app: &mut App, request_id: u32, outcome: CommandOutcome) {
    app.world_mut().write_message(CommandReplied {
        request_id,
        outcome,
    });
    app.update();
}

fn log(app: &App) -> Vec<String> {
    app.world()
        .resource::<ConsoleLog>()
        .lines()
        .map(LogLine::plain)
        .collect()
}

fn controls_active(app: &mut App) -> bool {
    app.world_mut()
        .run_system_once(player_controls_active)
        .unwrap()
}

fn keys(app: &App) -> &ButtonInput<KeyCode> {
    app.world().resource::<ButtonInput<KeyCode>>()
}
