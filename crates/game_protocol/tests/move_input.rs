//! Wire format tests for `MoveInput`: round-trip, golden bytes, maximum size, rejection.

use game_protocol::MoveInput;
use proptest::prelude::*;

/// Upper bound of an encoded `MoveInput`: varint `u16` (up to 3 bytes) + `u8` + `i8`.
const MAX_ENCODED_SIZE: usize = 5;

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
    fn roundtrip(yaw in any::<u16>(), buttons in any::<u8>(), fly_speed in any::<i8>()) {
        let input = MoveInput { yaw, buttons, fly_speed };
        let bytes = encode(input);
        prop_assert!(bytes.len() <= MAX_ENCODED_SIZE);
        prop_assert_eq!(postcard::from_bytes::<MoveInput>(&bytes).unwrap(), input);
    }
}

#[test]
fn largest_input_fits_in_five_bytes() {
    let biggest = MoveInput {
        yaw: u16::MAX,
        buttons: u8::MAX,
        fly_speed: i8::MIN,
    };
    assert_eq!(encode(biggest).len(), MAX_ENCODED_SIZE);
}

/// The default input requests the base fly speed (level 0), so a client that never touches
/// the level flies as before protocol v6.
#[test]
fn default_input_requests_the_base_fly_speed() {
    assert_eq!(MoveInput::default().fly_speed, 0);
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
            fly_speed: 0,
        },
        MoveInput {
            yaw: 128, // first 2-byte varint
            buttons: MoveInput::FORWARD | MoveInput::SPRINT,
            fly_speed: 0,
        },
        MoveInput {
            yaw: 16_384, // quarter turn
            buttons: MoveInput::LEFT | MoveInput::JUMP,
            fly_speed: 0,
        },
        MoveInput {
            yaw: u16::MAX,
            buttons: MoveInput::BACK | MoveInput::RIGHT | MoveInput::SNEAK,
            fly_speed: 0,
        },
        MoveInput {
            yaw: 32_768, // half turn; flying up while sprinting forward (v5, ADR 0026)
            buttons: MoveInput::FORWARD | MoveInput::JUMP | MoveInput::SPRINT | MoveInput::FLY,
            fly_speed: 0,
        },
        // Fly speed levels (v6, ADR 0026 amendment): one raw byte, two's complement.
        MoveInput {
            yaw: 0,
            buttons: MoveInput::FLY | MoveInput::FORWARD,
            fly_speed: 6,
        },
        MoveInput {
            yaw: 0,
            buttons: MoveInput::FLY,
            fly_speed: -4,
        },
        MoveInput {
            yaw: 1,
            buttons: MoveInput::FLY,
            fly_speed: i8::MAX,
        },
        MoveInput {
            yaw: 1,
            buttons: MoveInput::FLY,
            fly_speed: i8::MIN,
        },
    ];
    let dump: String = cases
        .iter()
        .map(|&input| {
            let hex: Vec<String> = encode(input).iter().map(|b| format!("{b:02x}")).collect();
            format!(
                "yaw={:5} buttons={:#010b} fly_speed={:4} -> {}\n",
                input.yaw,
                input.buttons,
                input.fly_speed,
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
        fly_speed: -1,
    });
    for cut in 0..bytes.len() {
        assert!(postcard::from_bytes::<MoveInput>(&bytes[..cut]).is_err());
    }
}

#[test]
fn yaw_above_u16_is_rejected() {
    // Varint for 65_536 (one past u16::MAX), then a buttons byte and a fly speed byte.
    assert!(postcard::from_bytes::<MoveInput>(&[0x80, 0x80, 0x04, 0x00, 0x00]).is_err());
}
