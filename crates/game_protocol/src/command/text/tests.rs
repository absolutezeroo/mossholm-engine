//! Which text says a reply. Its words are tested where they are given: `game_client`
//! `console::tests`, `game_server` `commands::console::tests`.

use super::*;

/// The text's key and its arguments, as they are.
fn key_and_args(key: &str, args: &[&dyn Display]) -> String {
    let args: Vec<String> = args.iter().map(ToString::to_string).collect();
    format!("{key} [{}]", args.join("|"))
}

#[test]
fn a_reply_is_said_by_the_text_of_its_key_with_its_arguments() {
    let text = |key: &str, args: &[&str]| reply_text(&ReplyText::new(key, args), key_and_args);
    let replies: [(&str, &[&str], &str); 9] = [
        (
            "mossholm.whoami.console",
            &["owner"],
            "mossholm.whoami.console [owner]",
        ),
        (
            "mymod.warp.done",
            &["home", "3"],
            "mymod.warp.done [home|3]",
        ),
        // One reply, several sentences.
        ("mossholm.help.list", &[], "mossholm.help.none []"),
        (
            "mossholm.help.list",
            &["help, whoami", "tp"],
            "mossholm.help.list [help, whoami, tp]",
        ),
        (
            "mossholm.whoami",
            &["owner", ""],
            "mossholm.whoami.no_player [owner]",
        ),
        (
            "mossholm.whoami",
            &["owner", "7"],
            "mossholm.whoami.player [owner|7]",
        ),
        ("mossholm.whoami", &["owner"], "mossholm.whoami [owner]"),
        (
            "mossholm.target.offline",
            &[],
            "mossholm.target.offline.unnamed []",
        ),
        (
            "mossholm.target.offline",
            &["7"],
            "mossholm.target.offline [7]",
        ),
    ];
    for (key, args, said) in replies {
        assert_eq!(text(key, args), said);
    }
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
