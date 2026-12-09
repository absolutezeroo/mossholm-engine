//! Wire format tests for `MoveInput`: round-trip, golden bytes, maximum size, rejection.

use game_protocol::MoveInput;
use proptest::prelude::*;

/// Upper bound of an encoded `MoveInput`: varint `u16` (up to 3 bytes) + `u8`.
const MAX_ENCODED_SIZE: usize = 4;

#[expect(
    clippy::unwrap_used,
    reason = "test helper outside #[test]: encoding a fixed-size struct into a Vec cannot fail"
)]
fn encode(input: MoveInput) -> Vec<u8> {
    postcard::to_stdvec(&input).unwrap()
}

proptest! {
    /// Every value survives the round trip and fits in `MAX_ENCODED_SIZE` bytes.
    #[test]
    fn roundtrip(yaw in any::<u16>(), buttons in any::<u8>()) {
        let input = MoveInput { yaw, buttons };
        let bytes = encode(input);
        prop_assert!(bytes.len() <= MAX_ENCODED_SIZE);
        prop_assert_eq!(postcard::from_bytes::<MoveInput>(&bytes).unwrap(), input);
    }
}

#[test]
fn largest_input_fits_in_four_bytes() {
    let biggest = MoveInput {
        yaw: u16::MAX,
        buttons: u8::MAX,
    };
    assert_eq!(encode(biggest).len(), MAX_ENCODED_SIZE);
}

/// Golden bytes: if this snapshot changes, the wire format changed. Bump PROTOCOL_VERSION,
/// add a PROTOCOL_CHANGELOG.md entry, and have a human review the snapshot.
#[test]
fn golden_wire_format() {
    let cases = [
        MoveInput::default(),
        MoveInput {
            yaw: 127, // last 1-byte varint
            buttons: MoveInput::FORWARD,
        },
        MoveInput {
            yaw: 128, // first 2-byte varint
            buttons: MoveInput::FORWARD | MoveInput::SPRINT,
        },
        MoveInput {
            yaw: 16_384, // quarter turn
            buttons: MoveInput::LEFT | MoveInput::JUMP,
        },
        MoveInput {
            yaw: u16::MAX,
            buttons: MoveInput::BACK | MoveInput::RIGHT | MoveInput::SNEAK,
        },
        MoveInput {
            yaw: 32_768, // half turn; flying up while sprinting forward (v5, ADR 0026)
            buttons: MoveInput::FORWARD | MoveInput::JUMP | MoveInput::SPRINT | MoveInput::FLY,
        },
    ];
    let dump: String = cases
        .iter()
        .map(|&input| {
            let hex: Vec<String> = encode(input).iter().map(|b| format!("{b:02x}")).collect();
            format!(
                "yaw={:5} buttons={:#010b} -> {}\n",
                input.yaw,
                input.buttons,
                hex.join(" ")
            )
        })
        .collect();
    insta::assert_snapshot!(dump);
}

#[test]
fn truncated_input_is_an_error_not_a_panic() {
    let bytes = encode(MoveInput {
        yaw: u16::MAX,
        buttons: MoveInput::JUMP,
    });
    for cut in 0..bytes.len() {
        assert!(postcard::from_bytes::<MoveInput>(&bytes[..cut]).is_err());
    }
}

#[test]
fn yaw_above_u16_is_rejected() {
    // Varint for 65_536 (one past u16::MAX), then a buttons byte.
    assert!(postcard::from_bytes::<MoveInput>(&[0x80, 0x80, 0x04, 0x00]).is_err());
}
