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

use bevy::camera_controller::free_camera::FreeCameraState;
use bevy::ecs::system::RunSystemOnce;
use bevy::input::InputPlugin;
use bevy::input::keyboard::NativeKeyCode;
use bevy::input_focus::{InputDispatchPlugin, InputFocusPlugin};
use bevy::picking::events::{PointerRelease, PointerState};
use bevy::ui::UiScale;
use bevy::ui_widgets::TextInputPlugin;
use bevy::window::{Ime, PrimaryWindow, Window};
use game_protocol::{BoundedText, CommandFailure, ReplyText};

use crate::debug::DebugSettings;

use super::history::HISTORY_LINES;
use super::text::{
    Segment, echo_line, failure_text, marked_line, outcome_lines, prepare_line, reply_text,
};
use super::*;
use crate::AppState;
use crate::debug::DebugAction;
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
        crate::debug::chord::plugin,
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

#[test]
fn t_opens_the_console_with_its_field_focused_and_the_t_is_not_typed() {
    let mut app = console_app();
    assert!(controls_active(&mut app));
    open(&mut app);
    let field = field(&mut app);
    assert_eq!(app.world().resource::<InputFocus>().get(), Some(field));
    // `EditableText::new("")`'s own caret move, and no `Insert("t")`.
    assert_eq!(pending(&mut app), [TextEdit::TextEnd(false)]);
    assert_eq!(field_text(&mut app), "");
    assert!(!controls_active(&mut app), "the keys are the console's");
}

/// AZERTY: `/` is Shift and the key at the US `.` (`KeyCode::Period`); matched on the
/// logical key, it opens wherever the layout puts it.
#[test]
fn slash_opens_the_console_by_its_logical_key_and_is_not_typed() {
    let mut app = console_app();
    tap(&mut app, KeyCode::Period, character("/"), Some("/"));
    assert_eq!(console(&app), Some(Console::Open));
    assert_eq!(pending(&mut app), [TextEdit::TextEnd(false)]);
}

/// OS repeats of the T that opened the console are not typed; once released, T types.
#[test]
fn holding_the_opening_key_types_nothing_until_it_is_released() {
    let mut app = console_app();
    press(&mut app, KeyCode::KeyT, character("t"), Some("t"));
    assert_eq!(console(&app), Some(Console::Open));
    for _ in 0..3 {
        key_event(
            &mut app,
            KeyCode::KeyT,
            character("t"),
            Some("t"),
            ButtonState::Pressed,
            true,
        );
        app.update();
    }
    assert_eq!(pending(&mut app), [TextEdit::TextEnd(false)]);
    release(&mut app, KeyCode::KeyT, character("t"));
    type_text(&mut app, "t");
    assert_eq!(
        pending(&mut app),
        [TextEdit::TextEnd(false), TextEdit::Insert("t".into())]
    );
}

#[test]
fn keys_typed_go_into_the_field_and_never_reach_gameplay_until_released() {
    let mut app = console_app();
    open(&mut app);
    type_text(&mut app, "tp 1");
    assert_eq!(
        pending(&mut app),
        [
            TextEdit::TextEnd(false),
            TextEdit::Insert("t".into()),
            TextEdit::Insert("p".into()),
            TextEdit::Insert(" ".into()),
            TextEdit::Insert("1".into()),
        ]
    );
    assert!(sent(&mut app).is_empty(), "typing sends nothing");

    // W held while typing: never pressed for gameplay, even once the console is closed,
    // until it is released (an OS repeat would press it again otherwise).
    press(&mut app, KeyCode::KeyW, character("w"), Some("w"));
    assert!(!keys(&app).pressed(KeyCode::KeyW));
    escape(&mut app);
    assert_eq!(console(&app), Some(Console::Closed));
    key_event(
        &mut app,
        KeyCode::KeyW,
        character("w"),
        Some("w"),
        ButtonState::Pressed,
        true,
    );
    app.update();
    assert!(!keys(&app).pressed(KeyCode::KeyW), "still the console's");
    release(&mut app, KeyCode::KeyW, character("w"));
    assert!(!keys(&app).just_released(KeyCode::KeyW));
    press(&mut app, KeyCode::KeyW, character("w"), Some("w"));
    assert!(keys(&app).pressed(KeyCode::KeyW), "a new press walks");
    assert!(controls_active(&mut app));
}

#[test]
fn enter_sends_the_line_once_without_its_slash_and_keeps_the_console_open() {
    let mut app = console_app();
    open(&mut app);
    set_field(&mut app, "/tp 1 2");
    // Two Enters in one frame (a key and a script, say): one request.
    for _ in 0..2 {
        key_event(
            &mut app,
            KeyCode::Enter,
            Key::Enter,
            None,
            ButtonState::Pressed,
            false,
        );
    }
    app.update();
    release(&mut app, KeyCode::Enter, Key::Enter);
    assert_eq!(sent(&mut app), [request(0, "tp 1 2")]);
    assert_eq!(field_text(&mut app), "", "cleared once sent");
    assert_eq!(console(&app), Some(Console::Open));
    assert_eq!(log(&app), ["/tp 1 2"]);

    // Without a `/` too, the next id.
    send(&mut app, "help");
    assert_eq!(sent(&mut app), [request(1, "help")]);

    // Nothing to send: nothing happens.
    send(&mut app, "/  ");
    assert!(sent(&mut app).is_empty());
    assert_eq!(log(&app), ["/tp 1 2", "/help"]);

    // A line typed afterwards waits for its own Enter (the request flag is spent by a send).
    set_field(&mut app, "whoami");
    for _ in 0..3 {
        app.update();
    }
    assert!(sent(&mut app).is_empty(), "never sent without Enter");
}

/// The numpad's Enter sends too.
#[test]
fn the_numpad_enter_sends() {
    let mut app = console_app();
    open(&mut app);
    set_field(&mut app, "help");
    tap(&mut app, KeyCode::NumpadEnter, Key::Enter, None);
    assert_eq!(sent(&mut app), [request(0, "help")]);
}

/// Bevy's text field blurs on Escape during its focus dispatch and lets the key go on: without
/// the console's own handling, the same press would also open the pause.
#[test]
fn escape_closes_the_console_and_never_opens_the_pause() {
    let mut app = console_app();
    open(&mut app);
    press(&mut app, KeyCode::Escape, Key::Escape, None);
    assert_eq!(console(&app), Some(Console::Closed));
    assert_eq!(pause(&app), Some(Pause::Running));
    assert!(
        fields(&mut app).is_empty(),
        "the field goes with the console"
    );

    // Escape still held: its OS repeats are not a new Escape for the pause.
    key_event(
        &mut app,
        KeyCode::Escape,
        Key::Escape,
        None,
        ButtonState::Pressed,
        true,
    );
    app.update();
    assert_eq!(pause(&app), Some(Pause::Running));
    release(&mut app, KeyCode::Escape, Key::Escape);

    // A new Escape is the pause's.
    escape(&mut app);
    assert_eq!(pause(&app), Some(Pause::Paused));
}

/// Escape closes the console even when its field lost the focus (a click on the world), and
/// the pause stays shut: the field's "typing" guard does not hold then, the console's own
/// reading of Escape and the pause's console guard do (failed with both removed).
#[test]
fn escape_without_the_fields_focus_closes_the_console_not_into_the_pause() {
    let mut app = console_app();
    open(&mut app);
    app.world_mut().resource_mut::<InputFocus>().clear();
    press(&mut app, KeyCode::Escape, Key::Escape, None);
    release(&mut app, KeyCode::Escape, Key::Escape);
    assert_eq!(console(&app), Some(Console::Closed));
    assert_eq!(pause(&app), Some(Pause::Running));
}

#[test]
fn up_and_down_recall_the_lines_sent_then_the_line_being_typed() {
    let mut app = console_app();
    open(&mut app);
    send(&mut app, "one");
    send(&mut app, "/two");
    set_field(&mut app, "dr");
    let up = |app: &mut App| tap(app, KeyCode::ArrowUp, Key::ArrowUp, None);
    let down = |app: &mut App| tap(app, KeyCode::ArrowDown, Key::ArrowDown, None);

    up(&mut app);
    assert_eq!(field_text(&mut app), "/two");
    // The widget's `TextEdit::Up` dropped, the caret at the end.
    assert_eq!(pending(&mut app), [TextEdit::TextEnd(false)]);
    up(&mut app);
    assert_eq!(field_text(&mut app), "one");
    up(&mut app);
    assert_eq!(field_text(&mut app), "one", "nothing older");
    assert_eq!(pending(&mut app), [TextEdit::TextEnd(false)]);
    down(&mut app);
    assert_eq!(field_text(&mut app), "/two");
    down(&mut app);
    assert_eq!(
        field_text(&mut app),
        "dr",
        "the line being typed comes back"
    );
    down(&mut app);
    assert_eq!(field_text(&mut app), "dr");

    // A recalled line sends as typed.
    up(&mut app);
    enter(&mut app);
    assert_eq!(
        sent(&mut app),
        [request(0, "one"), request(1, "two"), request(2, "two")]
    );
}

/// Step D5-10: Tab completes the command's name from the server's list (its parts
/// assembled, a new first part replacing it): one match whole with a space, several to their
/// common prefix and listed in the log; nothing past the first word; the focus stays.
#[test]
fn tab_completes_command_names_from_the_servers_list() {
    let mut app = console_app();
    open(&mut app);
    let learn = |app: &mut App, first: bool, names: &[&str]| {
        app.world_mut().write_message(CommandNamesArrived {
            first,
            names: names.iter().map(|name| (*name).to_owned()).collect(),
        });
        app.update();
    };
    learn(&mut app, true, &["stale"]);
    learn(&mut app, true, &["help", "revoke"]);
    learn(&mut app, false, &["remember", "role"]);
    let tab = |app: &mut App| tap(app, KeyCode::Tab, Key::Tab, None);

    set_field(&mut app, "/he");
    tab(&mut app);
    assert_eq!(field_text(&mut app), "/help ");
    assert_eq!(pending(&mut app), [TextEdit::TextEnd(false)]);

    set_field(&mut app, "r");
    tab(&mut app);
    assert_eq!(field_text(&mut app), "r", "no longer common prefix");
    assert_eq!(
        log(&app).last().map(String::as_str),
        Some("remember  revoke  role")
    );
    set_field(&mut app, "rev");
    tab(&mut app);
    assert_eq!(field_text(&mut app), "revoke ");

    set_field(&mut app, "st");
    tab(&mut app);
    assert_eq!(field_text(&mut app), "st", "the first list was replaced");
    set_field(&mut app, "role 2 ");
    tab(&mut app);
    assert_eq!(
        field_text(&mut app),
        "role 2 ",
        "nothing past the first word"
    );
    assert_eq!(console(&app), Some(Console::Open));
}

#[test]
fn a_line_over_the_wire_bound_is_refused_here_and_kept_in_the_field() {
    let mut app = console_app();
    open(&mut app);
    // 300 characters (within the field's bound), 600 bytes.
    let long = "é".repeat(300);
    send(&mut app, &long);
    assert!(sent(&mut app).is_empty());
    assert_eq!(field_text(&mut app), long, "kept, to be shortened");
    assert_eq!(
        log(&app),
        ["Too long to send: 600 bytes, at most 512. Nothing was sent."]
    );

    // Exactly the bound once its `/` is removed: sent.
    let full = "a".repeat(MAX_COMMAND_LINE_BYTES);
    send(&mut app, &format!("/{full}"));
    assert_eq!(sent(&mut app), [request(0, &full)]);
}

#[test]
fn replies_are_matched_to_their_line_by_id_and_a_failure_marks_its_part() {
    let mut app = console_app();
    open(&mut app);
    send(&mut app, "tp 1 two");
    send(&mut app, "whoami");
    // Answered out of order: matched by id.
    reply(
        &mut app,
        1,
        CommandOutcome::Done(ReplyText::new("mossholm.whoami", &["player", "7"])),
    );
    reply(
        &mut app,
        0,
        CommandOutcome::Failed {
            failure: CommandFailure::NotAnInteger,
            start: 5,
            end: 8,
        },
    );
    assert_eq!(
        log(&app),
        [
            "/tp 1 two",
            "/whoami",
            "You are player, player 7.",
            "Expected a whole number.",
            "/tp 1 [two]",
        ]
    );
    let marked = app
        .world()
        .resource::<ConsoleLog>()
        .lines()
        .last()
        .unwrap()
        .clone();
    assert_eq!(
        marked.segments(),
        [
            Segment::new(Tone::Echo, "/tp 1 "),
            Segment::new(Tone::Mark, "[two]"),
        ]
    );
    // On screen, one text per line.
    let world = app.world_mut();
    let shown = world
        .query_filtered::<(), With<ConsoleLogLine>>()
        .iter(world)
        .count();
    assert_eq!(shown, 5);

    // A reply to no request of this session: shown, with no mark.
    reply(
        &mut app,
        99,
        CommandOutcome::Failed {
            failure: CommandFailure::UnknownCommand,
            start: 0,
            end: 2,
        },
    );
    assert_eq!(
        log(&app).last().map(String::as_str),
        Some("Unknown command (/help lists them).")
    );
}

/// Replies arrive while the console is closed too: shown when it opens again.
#[test]
fn a_reply_arriving_while_closed_is_shown_when_the_console_opens() {
    let mut app = console_app();
    open(&mut app);
    send(&mut app, "help");
    escape(&mut app);
    reply(
        &mut app,
        0,
        CommandOutcome::Done(ReplyText::new("mossholm.help.list", &["help, whoami"])),
    );
    assert_eq!(log(&app), ["/help", "Commands: help, whoami"]);
    open(&mut app);
    let world = app.world_mut();
    let shown = world
        .query_filtered::<(), With<ConsoleLogLine>>()
        .iter(world)
        .count();
    assert_eq!(shown, 2);
}

#[test]
fn the_console_does_not_open_while_paused_with_the_free_camera_or_with_f3_held() {
    let mut app = console_app();
    let t = |app: &mut App| tap(app, KeyCode::KeyT, character("t"), Some("t"));

    escape(&mut app);
    assert_eq!(pause(&app), Some(Pause::Paused));
    t(&mut app);
    assert_eq!(console(&app), Some(Console::Closed), "paused");
    escape(&mut app);
    assert_eq!(pause(&app), Some(Pause::Running));

    // With F3 held every key is the debug modifier's (the chord reader hides it).
    press(&mut app, KeyCode::F3, Key::F3, None);
    t(&mut app);
    tap(&mut app, KeyCode::Period, character("/"), Some("/"));
    assert_eq!(console(&app), Some(Console::Closed), "F3 held");
    release(&mut app, KeyCode::F3, Key::F3);

    let mut free = FreeCameraState::default();
    free.enabled = true;
    let camera = app.world_mut().spawn(free).id();
    press(&mut app, KeyCode::KeyT, character("t"), Some("t"));
    assert_eq!(console(&app), Some(Console::Closed), "free camera");
    app.world_mut()
        .get_mut::<FreeCameraState>(camera)
        .unwrap()
        .enabled = false;
    // The press is still in Bevy's message buffer (two frames): read once, when the console
    // could not open, it never opens it later.
    app.update();
    assert_eq!(console(&app), Some(Console::Closed), "a press read once");
    release(&mut app, KeyCode::KeyT, character("t"));

    // Nothing in the way: T opens it.
    t(&mut app);
    assert_eq!(console(&app), Some(Console::Open));
}

#[test]
fn leaving_the_game_closes_the_console() {
    let mut app = console_app();
    open(&mut app);
    app.world_mut()
        .resource_mut::<NextState<ClientPhase>>()
        .set(ClientPhase::Offline);
    app.update();
    assert_eq!(console(&app), None);
    assert!(fields(&mut app).is_empty());
}

#[test]
fn the_log_keeps_its_newest_lines_and_request_ids_wrap() {
    let mut log = ConsoleLog::default();
    for i in 0..LOG_LINES + 10 {
        log.push(LogLine::one(Tone::Reply, &i.to_string()));
    }
    let lines: Vec<String> = log.lines().map(LogLine::plain).collect();
    assert_eq!(lines.len(), LOG_LINES);
    assert_eq!(lines.first().map(String::as_str), Some("10"));

    let mut log = ConsoleLog {
        next_request_id: u32::MAX,
        ..ConsoleLog::default()
    };
    assert_eq!(log.send("a"), u32::MAX);
    assert_eq!(log.send("b"), 0);
}

#[test]
fn replies_render_the_built_in_keys_in_english_and_others_as_key_and_arguments() {
    let text = |key: &str, args: &[&str]| reply_text(&ReplyText::new(key, args));
    assert_eq!(
        text("mossholm.help.list", &["help, whoami", "tp"]),
        "Commands: help, whoami, tp"
    );
    assert_eq!(text("mossholm.help.list", &[]), "You may run no command.");
    assert_eq!(
        text("mossholm.help.command", &["tp", "Teleport a player"]),
        "/tp: Teleport a player"
    );
    assert_eq!(
        text("mossholm.help.unknown", &["fly"]),
        "Unknown command: /fly"
    );
    assert_eq!(
        text("mossholm.whoami", &["admin", "42"]),
        "You are admin, player 42."
    );
    assert_eq!(
        text("mossholm.whoami", &["player", ""]),
        "You are player (no player yet)."
    );
    // Unknown keys, and known keys with unexpected arguments.
    assert_eq!(
        text("mymod.warp.done", &["home", "3"]),
        "mymod.warp.done: home, 3"
    );
    assert_eq!(text("mymod.ok", &[]), "mymod.ok");
    assert_eq!(
        text("mossholm.help.command", &["tp"]),
        "mossholm.help.command: tp"
    );
    // Roles and grants (step D5-5c1).
    assert_eq!(
        text("mossholm.role.set", &["2", "moderator"]),
        "Player 2 is now moderator."
    );
    assert_eq!(
        text("mossholm.revoke.none", &["2", "mossholm.kick"]),
        "Player 2 was not granted mossholm.kick."
    );
    assert_eq!(
        text("mossholm.rule.target_not_below", &[]),
        "That player ranks at or above you."
    );
    assert_eq!(
        text("mossholm.target.offline", &["9"]),
        "Player 9 is not online."
    );
}

#[test]
fn failures_render_in_english() {
    assert_eq!(
        failure_text(&CommandFailure::OutOfRange { min: -5, max: 5 }),
        "Out of range: from -5 to 5."
    );
    assert_eq!(
        failure_text(&CommandFailure::MissingArgument(
            BoundedText::new("target").unwrap()
        )),
        "Missing argument: target."
    );
    assert_eq!(
        failure_text(&CommandFailure::Refused(ReplyText::new(
            "mossholm.help.unknown",
            &["ban"]
        ))),
        "Unknown command: /ban"
    );
    assert_eq!(
        failure_text(&CommandFailure::TooLong { max: 256 }),
        "The command is too long (at most 256 bytes)."
    );
}

#[test]
fn the_failing_part_is_marked_only_on_a_valid_range_of_the_line() {
    let plain = |line: Option<LogLine>| line.map(|line| line.plain());
    assert_eq!(
        plain(marked_line("tp 1 two", 5, 8)),
        Some("/tp 1 [two]".to_owned())
    );
    assert_eq!(
        plain(marked_line("tp 1 two 3", 5, 8)),
        Some("/tp 1 [two] 3".to_owned())
    );
    // Empty: something is missing there.
    assert_eq!(
        plain(marked_line("tp 1", 4, 4)),
        Some("/tp 1<--[HERE]".to_owned())
    );
    // From the network: off a character boundary, past the end, reversed.
    assert_eq!(plain(marked_line("é", 1, 2)), None);
    assert_eq!(plain(marked_line("tp", 1, 9)), None);
    assert_eq!(plain(marked_line("tp", 2, 1)), None);

    // No line known: the failure alone.
    let failed = CommandOutcome::Failed {
        failure: CommandFailure::NotAChoice,
        start: 0,
        end: 1,
    };
    assert_eq!(
        outcome_lines(None, &failed),
        [LogLine::one(Tone::Error, "Not one of the accepted values.")]
    );
    assert_eq!(outcome_lines(Some("x"), &failed).len(), 2);
}

#[test]
fn a_reply_shows_on_one_line() {
    assert_eq!(
        reply_text(&ReplyText::new("mymod.say", &["a\nb\tc"])),
        "mymod.say: a\nb\tc"
    );
    assert_eq!(
        LogLine::one(Tone::Reply, "a\nb\tc").plain(),
        "a b c",
        "control characters shown as spaces"
    );
    assert_eq!(echo_line("help").plain(), "/help");
}

#[test]
fn the_line_loses_one_leading_slash_and_is_bounded_in_bytes() {
    let ready = |line: &str| Prepared::Ready(CommandLine::new(line).unwrap());
    assert_eq!(prepare_line("/help"), ready("help"));
    assert_eq!(prepare_line("help"), ready("help"));
    assert_eq!(prepare_line("//x"), ready("/x"));
    assert_eq!(prepare_line(""), Prepared::Nothing);
    assert_eq!(prepare_line("/ "), Prepared::Nothing);
    let full = "a".repeat(MAX_COMMAND_LINE_BYTES);
    assert_eq!(prepare_line(&full), ready(&full));
    assert_eq!(
        prepare_line(&format!("{full}a")),
        Prepared::TooLong {
            bytes: MAX_COMMAND_LINE_BYTES + 1
        }
    );
    // Bytes, not characters.
    assert_eq!(
        prepare_line(&"é".repeat(257)),
        Prepared::TooLong { bytes: 514 }
    );
}

#[test]
fn the_history_is_bounded_and_skips_a_repeated_line() {
    let mut history = CommandHistory::default();
    history.push("a");
    history.push("a");
    assert_eq!(history.lines().collect::<Vec<_>>(), ["a"]);
    for i in 0..HISTORY_LINES + 5 {
        history.push(&i.to_string());
    }
    let lines: Vec<&str> = history.lines().collect();
    assert_eq!(lines.len(), HISTORY_LINES);
    assert_eq!(lines.first(), Some(&"5"));

    // Nothing recalled: Down leaves the field alone.
    assert_eq!(history.newer(), None);
    assert_eq!(history.older("draft"), Some("36"));
    assert_eq!(history.newer(), Some("draft".to_owned()));
}

/// Review of D5-7a: with the console open and its field's focus lost (a click on the world
/// clears it before the field takes it back), the player's controls stay off: only the
/// console's own term in `player_controls_active` keeps that click from grabbing the cursor
/// and editing a block.
#[test]
fn the_players_controls_stay_off_while_the_console_is_open_without_focus() {
    let mut app = console_app();
    open(&mut app);
    app.world_mut().resource_mut::<InputFocus>().clear();
    assert!(!controls_active(&mut app));
}

/// A held Enter (its repeats) sends nothing more than its first press.
#[test]
fn a_held_enter_sends_once() {
    let mut app = console_app();
    open(&mut app);
    set_field(&mut app, "help");
    key_event(
        &mut app,
        KeyCode::Enter,
        Key::Enter,
        None,
        ButtonState::Pressed,
        true,
    );
    app.update();
    assert!(sent(&mut app).is_empty(), "a repeat is not a press");
}

/// A key held from before the console opened no longer reaches gameplay while it is open.
#[test]
fn a_key_held_before_opening_is_hidden_while_open() {
    let mut app = console_app();
    key_event(
        &mut app,
        KeyCode::KeyW,
        Key::Character("w".into()),
        Some("w"),
        ButtonState::Pressed,
        false,
    );
    app.update();
    assert!(keys(&app).pressed(KeyCode::KeyW));
    open(&mut app);
    app.update();
    assert!(!keys(&app).pressed(KeyCode::KeyW));
}

/// The log is rebuilt only when it changes, never every frame.
#[test]
fn the_log_is_not_rebuilt_on_quiet_frames() {
    let mut app = console_app();
    open(&mut app);
    send(&mut app, "help");
    let lines = |app: &mut App| {
        let world = app.world_mut();
        world
            .query_filtered::<Entity, With<ConsoleLogLine>>()
            .iter(world)
            .collect::<Vec<_>>()
    };
    let before = lines(&mut app);
    assert!(!before.is_empty());
    app.update();
    app.update();
    assert_eq!(lines(&mut app), before);
}

/// T and Escape in one frame: the pause's Escape wins, the console stays closed.
#[test]
fn t_and_escape_in_one_frame_never_open_both() {
    let mut app = console_app();
    key_event(
        &mut app,
        KeyCode::KeyT,
        Key::Character("t".into()),
        Some("t"),
        ButtonState::Pressed,
        false,
    );
    key_event(
        &mut app,
        KeyCode::Escape,
        Key::Escape,
        None,
        ButtonState::Pressed,
        false,
    );
    app.update();
    app.update();
    assert_ne!(console(&app), Some(Console::Open));
}

/// Step D5-10: the list kept for completion stops at `MAX_KNOWN_COMMANDS` whatever a server
/// sends, and a first part starts it again.
#[test]
fn known_commands_are_capped_and_a_first_part_starts_again() {
    let mut known = KnownCommands::default();
    for part in 0..40 {
        known.learn(&CommandNamesArrived {
            first: part == 0,
            names: (0..32).map(|index| format!("c{part}_{index}")).collect(),
        });
    }
    assert_eq!(known.names.len(), MAX_KNOWN_COMMANDS);
    known.learn(&CommandNamesArrived {
        first: true,
        names: vec!["help".to_owned()],
    });
    assert_eq!(known.names, ["help"]);
}
