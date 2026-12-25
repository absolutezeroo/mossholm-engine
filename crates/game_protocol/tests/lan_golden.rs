//! The golden bytes of the LAN token exchange (protocol v10) and of LAN discovery (v11): watched by `cargo xtask
//! protocol-check` like the snapshot folders, so any change of these bytes needs a
//! `PROTOCOL_VERSION` bump and a changelog entry, and the owner reviews it in the diff.
//! Nothing else goes in this file (a new test elsewhere is not a format change).

#[path = "support/wire.rs"]
mod wire;

use game_protocol::{
    CONNECT_TOKEN_LEN, ConnectTokenBytes, DeviceId, LanAnnouncement, PROTOCOL_VERSION,
    PreGameToClient, RefusalReason, TokenRefusal, TokenReply, TokenRequest, device_user_data,
};
use wire::{encode, hex};

#[test]
fn golden_wire_format() {
    assert_eq!(
        PROTOCOL_VERSION, 23,
        "a new version: update these bytes and their comment"
    );
    // "VXLN", version 23 (varint), code 123456 (varint c0 c4 07), the device's 16 bytes.
    assert_eq!(
        hex(&TokenRequest::new(123_456, DeviceId([0xab; 16]))),
        "56 58 4c 4e 17 c0 c4 07 ab ab ab ab ab ab ab ab ab ab ab ab ab ab ab ab"
    );
    assert_eq!(hex(&TokenReply::Refused(TokenRefusal::WrongCode)), "01 00");
    assert_eq!(
        hex(&TokenReply::Refused(TokenRefusal::TooManyAttempts)),
        "01 01"
    );
    assert_eq!(
        hex(&TokenReply::Refused(TokenRefusal::OtherVersion)),
        "01 02"
    );
    assert_eq!(hex(&TokenReply::Refused(TokenRefusal::Full)), "01 03");
    assert_eq!(
        hex(&TokenReply::Refused(TokenRefusal::InvalidDevice)),
        "01 04"
    );
    // Variant 0, length 2048 (varint 80 10), then the token's bytes.
    let token = encode(&TokenReply::Token(ConnectTokenBytes::new(
        [7; CONNECT_TOKEN_LEN],
    )));
    assert_eq!(token.len(), 2051);
    assert_eq!(token.get(..4), Some(&[0x00, 0x80, 0x10, 0x07][..]));
    // The pre-game refusal added in v10 (the others are in `pre_game__golden_wire_format`).
    assert_eq!(
        hex(&PreGameToClient::Refused(RefusalReason::NoIdentity)),
        "02 04"
    );
    // Discovery (v11): "VXAN", the version (23 now), port 51234 (varint a2 90 03), the name "Cozy" (varint
    // length 4, then its UTF-8 bytes).
    assert_eq!(
        hex(&LanAnnouncement::new(51_234, "Cozy")),
        "56 58 41 4e 17 a2 90 03 04 43 6f 7a 79"
    );
    // The token's user data: "VXDEV001", the device, then zeros.
    let data = device_user_data(DeviceId([0xcd; 16]));
    assert_eq!(data.get(..8), Some(&b"VXDEV001"[..]));
    assert_eq!(data.get(8..24), Some(&[0xcd; 16][..]));
    assert!(
        data.get(24..)
            .is_some_and(|rest| rest.iter().all(|&b| b == 0))
    );
}
