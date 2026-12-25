//! The replies in the log: matched to their line, written in English, the failing part marked, the
//! newest kept.

use game_protocol::{BoundedText, CommandFailure, ReplyText};

use super::{console_app, escape, log, open, reply, send};
use crate::console::text::{
    Segment, echo_line, failure_text, marked_line, outcome_lines, reply_text,
};
use crate::console::*;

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
    let text = |key: &str, args: &[&str]| reply_text(&ReplyText::new(key, args), &Texts::default());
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
    let failure_text = |failure: &CommandFailure| failure_text(failure, &Texts::default());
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
        outcome_lines(None, &failed, &Texts::default()),
        [LogLine::one(Tone::Error, "Not one of the accepted values.")]
    );
    assert_eq!(
        outcome_lines(Some("x"), &failed, &Texts::default()).len(),
        2
    );
}

#[test]
fn a_reply_shows_on_one_line() {
    assert_eq!(
        reply_text(
            &ReplyText::new("mymod.say", &["a\nb\tc"]),
            &Texts::default()
        ),
        "mymod.say: a\nb\tc"
    );
    assert_eq!(
        LogLine::one(Tone::Reply, "a\nb\tc").plain(),
        "a b c",
        "control characters shown as spaces"
    );
    assert_eq!(echo_line("help").plain(), "/help");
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
