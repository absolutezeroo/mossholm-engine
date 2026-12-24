//! The line being written: sent once, recalled from the history, completed, and refused past its
//! bound.

use super::{
    console, console_app, enter, field_text, key_event, log, open, pending, release, request, send,
    sent, set_field, tap,
};
use crate::console::history::HISTORY_LINES;
use crate::console::text::prepare_line;
use crate::console::*;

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
