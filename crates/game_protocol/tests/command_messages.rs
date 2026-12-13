//! Command messages (protocol v12, ADR 0031): round trips, bounds refused at decode before
//! any allocation past them, and the largest message under the 1,200-byte budget.

#[path = "support/wire.rs"]
#[expect(
    dead_code,
    reason = "these tests use `encode` only; `hex` is for the goldens"
)]
mod wire;

use game_protocol::{
    BoundedList, BoundedText, ClientIntent, CommandFailure, CommandLine, CommandOutcome,
    MAX_COMMAND_LINE_BYTES, MAX_COMMAND_NAME_BYTES, MAX_COMMAND_NAMES_PER_PART,
    MAX_REPLY_ARG_BYTES, MAX_REPLY_ARGS, MAX_REPLY_KEY_BYTES, ReplyText, WorldToClient,
};
use proptest::prelude::*;
use wire::encode;

fn reply(key: &str, args: &[&str]) -> ReplyText {
    ReplyText::new(key, args)
}

proptest! {
    #[test]
    fn commands_round_trip(request_id in any::<u32>(), line in "\\PC{0,120}") {
        let message = ClientIntent::Command {
            request_id,
            line: CommandLine::new(&line).unwrap(),
        };
        let bytes = encode(&message);
        prop_assert_eq!(postcard::from_bytes::<ClientIntent>(&bytes).unwrap(), message);
    }

    #[test]
    fn replies_round_trip(
        request_id in any::<u32>(),
        key in "[a-z.]{0,64}",
        args in prop::collection::vec("\\PC{0,30}", 0..=MAX_REPLY_ARGS),
        start in any::<u16>(),
        end in any::<u16>(),
    ) {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        for outcome in [
            CommandOutcome::Done(reply(&key, &args)),
            CommandOutcome::Failed { failure: CommandFailure::Refused(reply(&key, &args)), start, end },
            CommandOutcome::Failed {
                failure: CommandFailure::OutOfRange { min: i64::MIN, max: i64::MAX },
                start,
                end,
            },
        ] {
            let message = WorldToClient::CommandReply { request_id, outcome };
            let bytes = encode(&message);
            prop_assert_eq!(postcard::from_bytes::<WorldToClient>(&bytes).unwrap(), message);
        }
    }

    /// Any bytes decode to a command within its bounds or fail, never a panic.
    #[test]
    fn any_bytes_are_a_bounded_command_or_an_error(bytes in prop::collection::vec(any::<u8>(), 0..700)) {
        if let Ok(ClientIntent::Command { line, .. }) = postcard::from_bytes::<ClientIntent>(&bytes) {
            prop_assert!(line.as_str().len() <= MAX_COMMAND_LINE_BYTES);
        }
        let _ = postcard::from_bytes::<WorldToClient>(&bytes);
    }
}

/// A line one byte past the bound is refused at decode; one at the bound passes. Built by
/// hand: `CommandLine::new` refuses to build the long one.
#[test]
fn a_line_past_the_bound_is_refused_at_decode() {
    let at = "a".repeat(MAX_COMMAND_LINE_BYTES);
    let past = "a".repeat(MAX_COMMAND_LINE_BYTES + 1);
    assert!(CommandLine::new(&past).is_none());
    let raw = |line: &str| encode(&(3_u8, 7_u32, line));
    assert!(postcard::from_bytes::<ClientIntent>(&raw(&at)).is_ok());
    assert!(postcard::from_bytes::<ClientIntent>(&raw(&past)).is_err());
}

/// More arguments than the bound, or an argument past its bound, are refused at decode.
#[test]
fn reply_bounds_are_checked_at_decode() {
    let args: Vec<&str> = vec!["x"; MAX_REPLY_ARGS + 1];
    // (Done = 0, key, args) as the wire carries them, built from plain types.
    let too_many = encode(&(5_u8, 1_u32, 0_u8, "key", args));
    assert!(postcard::from_bytes::<WorldToClient>(&too_many).is_err());
    let long_arg = "y".repeat(MAX_REPLY_ARG_BYTES + 1);
    let too_long = encode(&(5_u8, 1_u32, 0_u8, "key", vec![long_arg.as_str()]));
    assert!(postcard::from_bytes::<WorldToClient>(&too_long).is_err());
    let long_key = "k".repeat(MAX_REPLY_KEY_BYTES + 1);
    let bad_key = encode(&(5_u8, 1_u32, 0_u8, long_key.as_str(), Vec::<&str>::new()));
    assert!(postcard::from_bytes::<WorldToClient>(&bad_key).is_err());
}

/// Building a reply cuts what is too long on a character boundary instead of failing.
#[test]
fn replies_are_cut_to_their_bounds() {
    let long = "é".repeat(MAX_REPLY_ARG_BYTES);
    let many: Vec<&str> = vec![long.as_str(); MAX_REPLY_ARGS + 3];
    let text = ReplyText::new(&"k".repeat(200), &many);
    assert_eq!(text.key.as_str().len(), MAX_REPLY_KEY_BYTES);
    assert_eq!(text.args.as_slice().len(), MAX_REPLY_ARGS);
    for arg in text.args.as_slice() {
        assert!(arg.as_str().len() <= MAX_REPLY_ARG_BYTES);
        assert!(arg.as_str().chars().all(|c| c == 'é'));
    }
    assert_eq!(
        BoundedText::<3>::truncated("aé").as_str(),
        "aé",
        "3 bytes fit"
    );
    assert_eq!(BoundedText::<2>::truncated("aé").as_str(), "a");
}

/// The largest command and the largest reply stay under 1,200 bytes (one packet).
#[test]
fn the_largest_messages_fit_a_packet() {
    let line = "€".repeat(MAX_COMMAND_LINE_BYTES / 3);
    let command = encode(&ClientIntent::Command {
        request_id: u32::MAX,
        line: CommandLine::new(&line).unwrap(),
    });
    assert!(command.len() < 1_200, "{}", command.len());
    let arg = "€".repeat(MAX_REPLY_ARG_BYTES / 3);
    let args: Vec<&str> = vec![arg.as_str(); MAX_REPLY_ARGS];
    let largest = reply(&"k".repeat(MAX_REPLY_KEY_BYTES), &args);
    let message = encode(&WorldToClient::CommandReply {
        request_id: u32::MAX,
        outcome: CommandOutcome::Failed {
            failure: CommandFailure::Refused(largest),
            start: u16::MAX,
            end: u16::MAX,
        },
    });
    assert!(message.len() < 1_200, "{}", message.len());
    // The fullest part of the command names (step D5-10).
    let name = BoundedText::new(&"n".repeat(MAX_COMMAND_NAME_BYTES)).unwrap();
    let names = encode(&WorldToClient::CommandNames {
        first: true,
        names: BoundedList::new(vec![name; MAX_COMMAND_NAMES_PER_PART]).unwrap(),
    });
    assert!(names.len() < 1_200, "{}", names.len());
}

proptest! {
    /// Step D5-10: any part of command names round trips.
    #[test]
    fn command_names_round_trip(
        first in any::<bool>(),
        names in proptest::collection::vec("[a-z0-9_:-]{0,32}", 0..=MAX_COMMAND_NAMES_PER_PART),
    ) {
        let names: Vec<BoundedText<MAX_COMMAND_NAME_BYTES>> =
            names.iter().map(|name| BoundedText::new(name).unwrap()).collect();
        let message = WorldToClient::CommandNames {
            first,
            names: BoundedList::new(names).unwrap(),
        };
        let back: WorldToClient = postcard::from_bytes(&encode(&message)).unwrap();
        prop_assert_eq!(back, message);
    }
}

/// Step D5-10: a part past its count of names, or a name past its length, is refused at
/// decode; a valid part round trips.
#[test]
fn command_name_bounds_are_checked_at_decode() {
    let part = |count: usize, len: usize| {
        let mut bytes = vec![6u8, 1];
        bytes.push(u8::try_from(count).unwrap());
        for _ in 0..count {
            bytes.push(u8::try_from(len).unwrap());
            bytes.extend(std::iter::repeat_n(b'a', len));
        }
        postcard::from_bytes::<WorldToClient>(&bytes)
    };
    let fine = part(MAX_COMMAND_NAMES_PER_PART, MAX_COMMAND_NAME_BYTES).unwrap();
    assert!(
        matches!(fine, WorldToClient::CommandNames { first: true, names }
        if names.as_slice().len() == MAX_COMMAND_NAMES_PER_PART)
    );
    assert!(
        part(MAX_COMMAND_NAMES_PER_PART + 1, 1).is_err(),
        "too many names"
    );
    assert!(
        part(1, MAX_COMMAND_NAME_BYTES + 1).is_err(),
        "a name too long"
    );
}
