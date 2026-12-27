//! Damaged messages: every message of the golden files, and the ones
//! whose golden is written in a test, with bytes changed, cut, added, or a length made huge, read
//! by every decoder a peer can reach. Random bytes (the other tests here) stop at the first field;
//! a damaged message goes as deep as a hostile one.
//!
//! A new message is covered as soon as it has a line in a golden snapshot. A long run is
//! `cargo xtask long-tests damaged`.

#[expect(dead_code, reason = "only `encode` is used here")]
#[path = "support/wire.rs"]
mod wire;

use game_protocol::{
    Appearance, BoundedList, CONNECT_TOKEN_LEN, ClientIntent, ColorChoice, CommandFailure,
    CommandLine, CommandOutcome, ConnectTokenBytes, CreaturesToClient, DeviceId, FarToClient,
    LanAnnouncement, LayerChoice, LookName, MAX_ANNOUNCEMENT_LEN, MAX_REPLY_LEN, MAX_REQUEST_LEN,
    MoveInput, PreGameToClient, PreGameToServer, ReplyText, TokenRefusal, TokenReply, TokenRequest,
    UiToClient, WorldToClient, decode_announcement, decode_reply, decode_request,
};
use proptest::prelude::*;
use proptest::sample::Index;
use proptest::test_runner::TestCaseError;
use serde::{Serialize, de::DeserializeOwned};
use wire::encode;

/// The most bytes a client message may take (the crate's rule: one packet).
const MAX_CLIENT_MESSAGE: usize = 1200;

const GOLDEN_FILES: [&str; 7] = [
    include_str!("snapshots/creature_messages__golden_wire_format.snap"),
    include_str!("snapshots/edit_messages__golden_wire_format.snap"),
    include_str!("snapshots/far_messages__golden_wire_format.snap"),
    include_str!("snapshots/move_input__golden_wire_format.snap"),
    include_str!("snapshots/pre_game__golden_wire_format.snap"),
    include_str!("snapshots/ui_messages__golden_wire_format.snap"),
    include_str!("snapshots/world_to_client__golden_wire_format.snap"),
];

/// The bytes at the end of a golden line (`what it is: 00 01 ff`).
fn golden_bytes(line: &str) -> Vec<u8> {
    let mut bytes: Vec<u8> = line
        .rsplit(' ')
        .map_while(|word| {
            (word.len() == 2)
                .then(|| u8::from_str_radix(word, 16).ok())
                .flatten()
        })
        .collect();
    bytes.reverse();
    bytes
}

fn golden_lines() -> impl Iterator<Item = &'static str> {
    GOLDEN_FILES.into_iter().flat_map(|file| {
        // After the snapshot's header, which ends with the second `---`.
        let body = file.splitn(3, "---").nth(2).unwrap_or_default();
        body.lines().filter(|line| !line.trim().is_empty())
    })
}

/// The messages whose golden bytes are in `command_golden`, `appearance_golden`, `lan_golden`.
#[expect(clippy::unwrap_used, reason = "a test helper: the values are valid")]
fn written_messages() -> Vec<Vec<u8>> {
    let name = |text: &str| LookName::new(text).unwrap();
    let look = Appearance {
        shape: name("slim"),
        layers: BoundedList::new(vec![LayerChoice {
            category: name("hair"),
            layer: name("hair/long"),
        }])
        .unwrap(),
        colors: BoundedList::new(vec![ColorChoice {
            channel: name("hair"),
            entry: 3,
        }])
        .unwrap(),
        parts: BoundedList::new(vec![name("my_mod:wings")]).unwrap(),
    };
    let failure = CommandFailure::OutOfRange {
        min: -100,
        max: 100,
    };
    vec![
        encode(&ClientIntent::SetAppearance(look)),
        encode(&ClientIntent::Command {
            request_id: 7,
            line: CommandLine::new("tp 1").unwrap(),
        }),
        encode(&WorldToClient::CommandReply {
            request_id: 7,
            outcome: CommandOutcome::Done(ReplyText::new("ok", &["a"])),
        }),
        encode(&WorldToClient::CommandReply {
            request_id: 7,
            outcome: CommandOutcome::Failed {
                failure,
                start: 5,
                end: 8,
            },
        }),
        encode(&TokenRequest::new(123_456, DeviceId([0xab; 16]))),
        encode(&TokenReply::Refused(TokenRefusal::WrongCode)),
        encode(&TokenReply::Token(ConnectTokenBytes::new(
            [7; CONNECT_TOKEN_LEN],
        ))),
        encode(&LanAnnouncement::new(51_234, "Cozy")),
    ]
}

fn messages() -> Vec<Vec<u8>> {
    golden_lines()
        .map(golden_bytes)
        .chain(written_messages())
        .collect()
}

/// One thing done to a message's bytes.
#[derive(Debug, Clone)]
enum Damage {
    Set(Index, u8),
    FlipBit(Index, u8),
    Cut(Index),
    Remove(Index),
    Insert(Index, Vec<u8>),
    /// A length, a count or a number replaced by the largest `u32`, or by more than one holds.
    Huge(Index, bool),
}

impl Damage {
    fn apply(&self, bytes: &mut Vec<u8>) {
        if bytes.is_empty() {
            return;
        }
        match self {
            Self::Set(at, value) => *at.get_mut(bytes) = *value,
            Self::FlipBit(at, bit) => *at.get_mut(bytes) ^= 1 << (bit % 8),
            Self::Cut(at) => bytes.truncate(at.index(bytes.len())),
            Self::Remove(at) => {
                bytes.remove(at.index(bytes.len()));
            }
            Self::Insert(at, more) => {
                let at = at.index(bytes.len());
                bytes.splice(at..at, more.iter().copied());
            }
            Self::Huge(at, overflowing) => {
                let at = at.index(bytes.len());
                let last = if *overflowing { 0xff } else { 0x0f };
                bytes.splice(at..=at, [0xff, 0xff, 0xff, 0xff, last]);
            }
        }
    }
}

fn damage() -> impl Strategy<Value = Damage> {
    let at = any::<Index>;
    prop_oneof![
        (at(), any::<u8>()).prop_map(|(at, value)| Damage::Set(at, value)),
        (at(), any::<u8>()).prop_map(|(at, bit)| Damage::FlipBit(at, bit)),
        at().prop_map(Damage::Cut),
        at().prop_map(Damage::Remove),
        (at(), prop::collection::vec(any::<u8>(), 1..12))
            .prop_map(|(at, more)| Damage::Insert(at, more)),
        (at(), any::<bool>()).prop_map(|(at, overflowing)| Damage::Huge(at, overflowing)),
    ]
}

/// What a decoder accepted is a value of ours: it encodes within `max` bytes and reads back equal.
fn accepted<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(
    value: Option<T>,
    max: usize,
) -> Result<bool, TestCaseError> {
    let Some(value) = value else {
        return Ok(false);
    };
    let bytes = encode(&value);
    prop_assert!(
        bytes.len() <= max,
        "{} bytes > {max}: {value:?}",
        bytes.len()
    );
    let again = postcard::from_bytes::<T>(&bytes);
    prop_assert_eq!(again.as_ref(), Ok(&value));
    Ok(true)
}

/// Reads `bytes` as every message a peer can send; how many of them it was.
fn read_as_everything(bytes: &[u8]) -> Result<usize, TestCaseError> {
    let read = [
        // Client to server.
        accepted(
            postcard::from_bytes::<ClientIntent>(bytes).ok(),
            MAX_CLIENT_MESSAGE,
        )?,
        accepted(
            postcard::from_bytes::<PreGameToServer>(bytes).ok(),
            MAX_CLIENT_MESSAGE,
        )?,
        accepted(
            postcard::from_bytes::<MoveInput>(bytes).ok(),
            MAX_CLIENT_MESSAGE,
        )?,
        // Server to client: a client joins servers it knows nothing of.
        accepted(
            postcard::from_bytes::<WorldToClient>(bytes).ok(),
            usize::MAX,
        )?,
        accepted(postcard::from_bytes::<FarToClient>(bytes).ok(), usize::MAX)?,
        accepted(postcard::from_bytes::<UiToClient>(bytes).ok(), usize::MAX)?,
        accepted(
            postcard::from_bytes::<CreaturesToClient>(bytes).ok(),
            usize::MAX,
        )?,
        accepted(
            postcard::from_bytes::<PreGameToClient>(bytes).ok(),
            usize::MAX,
        )?,
        // The local network, before any identity.
        accepted(decode_request(bytes).ok(), MAX_REQUEST_LEN)?,
        accepted(decode_reply(bytes).ok(), MAX_REPLY_LEN)?,
        accepted(decode_announcement(bytes).ok(), MAX_ANNOUNCEMENT_LEN)?,
    ];
    Ok(read.into_iter().filter(|read| *read).count())
}

/// The messages the damage starts from are read: a change of the golden files' layout would
/// otherwise leave the test below with nothing.
#[test]
fn every_golden_message_is_read_undamaged() {
    let lines: Vec<&str> = golden_lines().collect();
    assert!(lines.len() >= 40, "{} golden lines", lines.len());
    for line in lines {
        let read = read_as_everything(&golden_bytes(line)).expect("a golden message");
        assert!(read > 0, "read by no decoder: {line}");
    }
    for bytes in written_messages() {
        let read = read_as_everything(&bytes).expect("a message of ours");
        assert!(read > 0, "read by no decoder: {bytes:02x?}");
    }
}

proptest! {
    /// Never a panic, and never a value past our bounds, whatever was done to a message.
    #[test]
    fn damaged_messages_are_refused_or_within_bounds(
        damages in prop::collection::vec(damage(), 1..5),
    ) {
        for mut bytes in messages() {
            for damage in &damages {
                damage.apply(&mut bytes);
            }
            read_as_everything(&bytes)?;
        }
    }
}
