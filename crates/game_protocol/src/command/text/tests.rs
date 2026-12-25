//! The shared reply text: what the operator console adds to the client's (whose own tests,
//! `game_client` `console::tests`, cover the built-in keys and failures).

use super::*;

#[test]
fn the_console_is_told_it_is_the_console() {
    assert_eq!(
        reply_text(&ReplyText::new("mossholm.whoami.console", &["owner"])),
        "You are the server console (owner)."
    );
}

#[test]
fn a_marked_line_prints_whole_with_its_slash_and_mark() {
    let shown = |line: &str, start: u16, end: u16| {
        MarkedLine::new(line, start, end).map(|marked| marked.to_string())
    };
    assert_eq!(shown("tp 1 two 3", 5, 8).as_deref(), Some("/tp 1 [two] 3"));
    assert_eq!(shown("tp 1", 4, 4).as_deref(), Some("/tp 1<--[HERE]"));
    assert_eq!(shown("é", 1, 2), None, "off a character boundary");
    assert_eq!(shown("tp", 1, 9), None, "past the end");
    assert_eq!(shown("tp", 2, 1), None, "reversed");
}

#[test]
fn printable_text_has_no_control_character() {
    assert_eq!(printable("a\nb\tc\u{1b}[2J"), "a b c [2J");
}

/// Failed before: a hostile host's reply, or a player's line on the operator's console, could
/// show its words in another order or hide some.
#[test]
fn printable_text_has_no_character_that_changes_how_it_reads() {
    // Right-to-left override, zero width space, line separator, byte order mark.
    assert_eq!(
        printable("op\u{202E}me\u{200B}\u{2028}é\u{FEFF}"),
        "op me  é "
    );
}
