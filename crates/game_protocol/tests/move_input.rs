//! Wire format tests for `MoveInput`: round-trip, golden bytes, maximum size, rejection.

#[path = "support/wire.rs"]
mod wire;

use game_protocol::MoveInput;
use proptest::prelude::*;
use wire::{encode, hex};

/// Upper bound of an encoded `MoveInput`: varint `u16` (up to 3 bytes) + `u8` + `i8` + `u8`
/// (`modes`, protocol v13) + `i8` (`pitch`, protocol v23).
const MAX_ENCODED_SIZE: usize = 7;

proptest! {
    /// Every value survives the round trip and fits in `MAX_ENCODED_SIZE` bytes.
    #[test]
    fn roundtrip(
        yaw in any::<u16>(),
        buttons in any::<u8>(),
        fly_speed in any::<i8>(),
        modes in any::<u8>(),
        pitch in any::<i8>(),
    ) {
        let input = MoveInput { yaw, buttons, fly_speed, modes, pitch };
        let bytes = encode(&input);
        prop_assert!(bytes.len() <= MAX_ENCODED_SIZE);
        prop_assert_eq!(postcard::from_bytes::<MoveInput>(&bytes).unwrap(), input);
    }
}

#[test]
fn largest_input_fits_in_seven_bytes() {
    let biggest = MoveInput {
        yaw: u16::MAX,
        buttons: u8::MAX,
        fly_speed: i8::MIN,
        modes: u8::MAX,
        pitch: i8::MIN,
    };
    assert_eq!(encode(&biggest).len(), MAX_ENCODED_SIZE);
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
            modes: 0,
            pitch: 0,
        },
        MoveInput {
            yaw: 128, // first 2-byte varint
            buttons: MoveInput::FORWARD | MoveInput::SPRINT,
            fly_speed: 0,
            modes: 0,
            pitch: 0,
        },
        MoveInput {
            yaw: 16_384, // quarter turn
            buttons: MoveInput::LEFT | MoveInput::JUMP,
            fly_speed: 0,
            modes: 0,
            pitch: 0,
        },
        MoveInput {
            yaw: u16::MAX,
            buttons: MoveInput::BACK | MoveInput::RIGHT | MoveInput::SNEAK,
            fly_speed: 0,
            modes: 0,
            pitch: 0,
        },
        MoveInput {
            yaw: 32_768, // half turn; flying up while sprinting forward (v5, ADR 0026)
            buttons: MoveInput::FORWARD | MoveInput::JUMP | MoveInput::SPRINT | MoveInput::FLY,
            fly_speed: 0,
            modes: 0,
            pitch: 0,
        },
        // Fly speed levels (v6, ADR 0026 amendment): one raw byte, two's complement.
        MoveInput {
            yaw: 0,
            buttons: MoveInput::FLY | MoveInput::FORWARD,
            fly_speed: 6,
            modes: 0,
            pitch: 0,
        },
        MoveInput {
            yaw: 0,
            buttons: MoveInput::FLY,
            fly_speed: -4,
            modes: 0,
            pitch: 0,
        },
        MoveInput {
            yaw: 1,
            buttons: MoveInput::FLY,
            fly_speed: i8::MAX,
            modes: 0,
            pitch: 0,
        },
        MoveInput {
            yaw: 1,
            buttons: MoveInput::FLY,
            fly_speed: i8::MIN,
            modes: 0,
            pitch: 0,
        },
        // Modes (v13, ADR 0031): one raw byte; noclip is bit 0, the other bits spare.
        MoveInput {
            yaw: 0,
            buttons: MoveInput::FLY | MoveInput::FORWARD,
            fly_speed: 0,
            modes: MoveInput::NOCLIP,
            pitch: 0,
        },
        MoveInput {
            yaw: 0,
            buttons: 0,
            fly_speed: 0,
            modes: u8::MAX,
            pitch: 0,
        },
        // The camera's pitch (v23, ADR 0074): one raw byte, two's complement.
        MoveInput {
            yaw: 128,
            buttons: MoveInput::FORWARD,
            fly_speed: 0,
            modes: 0,
            pitch: 64,
        },
        MoveInput {
            yaw: 0,
            buttons: 0,
            fly_speed: 0,
            modes: 0,
            pitch: -127,
        },
    ];
    let dump: String = cases
        .iter()
        .map(|input| {
            format!(
                "yaw={:5} buttons={:#010b} fly_speed={:4} modes={:#010b} pitch={:4} -> {}\n",
                input.yaw,
                input.buttons,
                input.fly_speed,
                input.modes,
                input.pitch,
                hex(input)
            )
        })
        .collect();
    insta::assert_snapshot!(dump);
}

#[test]
fn truncated_input_is_an_error_not_a_panic() {
    let bytes = encode(&MoveInput {
        yaw: u16::MAX,
        buttons: MoveInput::JUMP,
        fly_speed: -1,
        modes: MoveInput::NOCLIP,
        pitch: 5,
    });
    for cut in 0..bytes.len() {
        assert!(postcard::from_bytes::<MoveInput>(&bytes[..cut]).is_err());
    }
}

#[test]
fn yaw_above_u16_is_rejected() {
    // Varint for 65_536 (one past u16::MAX), then a buttons, a fly speed, a modes and a pitch
    // byte: whole, so only the yaw can be refused.
    assert!(
        postcard::from_bytes::<MoveInput>(&[0x80, 0x80, 0x04, 0x00, 0x00, 0x00, 0x00]).is_err()
    );
    assert!(postcard::from_bytes::<MoveInput>(&[0xff, 0xff, 0x03, 0x00, 0x00, 0x00, 0x00]).is_ok());
}
