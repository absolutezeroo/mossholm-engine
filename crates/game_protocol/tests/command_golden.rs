//! The golden bytes of the command messages (protocol v12, ADR 0031): watched by `cargo xtask
//! protocol-check` like the snapshot folders, so any change of these bytes needs a
//! `PROTOCOL_VERSION` bump and a changelog entry, and the owner reviews it in the diff.
//! Nothing else goes in this file (a new test elsewhere is not a format change).

#[path = "support/wire.rs"]
mod wire;

use game_protocol::{
    BoundedList, BoundedText, ClientIntent, CommandFailure, CommandLine, CommandOutcome, ReplyText,
    WorldToClient,
};
use wire::hex;

#[test]
fn golden_wire_format() {
    // `ClientIntent` variant 3, request 7, the line "tp 1" (varint length 4, then UTF-8).
    assert_eq!(
        hex(&ClientIntent::Command {
            request_id: 7,
            line: CommandLine::new("tp 1").unwrap(),
        }),
        "03 07 04 74 70 20 31"
    );
    // `WorldToClient` variant 5, request 7, `Done` (0), key "ok" (2 bytes), one argument "a".
    assert_eq!(
        hex(&WorldToClient::CommandReply {
            request_id: 7,
            outcome: CommandOutcome::Done(ReplyText::new("ok", &["a"])),
        }),
        "05 07 00 02 6f 6b 01 01 61"
    );
    // `Failed` (1): `OutOfRange` (8) with zigzag varints -100 and 100, then the span 5..8.
    assert_eq!(
        hex(&WorldToClient::CommandReply {
            request_id: 7,
            outcome: CommandOutcome::Failed {
                failure: CommandFailure::OutOfRange {
                    min: -100,
                    max: 100
                },
                start: 5,
                end: 8,
            },
        }),
        "05 07 01 08 c7 01 c8 01 05 08"
    );
    // Every failure's tag, in order: appended at the end only.
    let failures = [
        CommandFailure::Empty,
        CommandFailure::TooLong { max: 0 },
        CommandFailure::TooManyTokens,
        CommandFailure::UnterminatedQuote,
        CommandFailure::UnknownCommand,
        CommandFailure::MissingArgument(BoundedText::default()),
        CommandFailure::UnexpectedArgument,
        CommandFailure::NotAnInteger,
        CommandFailure::OutOfRange { min: 0, max: 0 },
        CommandFailure::NotAChoice,
        CommandFailure::Refused(ReplyText::default()),
        CommandFailure::RateLimited,
    ];
    for (tag, failure) in failures.into_iter().enumerate() {
        assert!(hex(&failure).starts_with(&format!("{tag:02x}")), "{tag}");
    }
    // v13 (step D5-10): `WorldToClient` variant 6, `first` (1), two names "help" and "tp"
    // (varint count, then each as varint length and UTF-8).
    let names = ["help", "tp"].map(|name| BoundedText::new(name).unwrap());
    assert_eq!(
        hex(&WorldToClient::CommandNames {
            first: true,
            names: BoundedList::new(names.to_vec()).unwrap(),
        }),
        "06 01 02 04 68 65 6c 70 02 74 70"
    );
}
