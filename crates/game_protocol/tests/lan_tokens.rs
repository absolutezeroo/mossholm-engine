//! Wire format tests for the LAN token exchange (protocol v10, step LAN-2): round trip, pinned
//! bytes, sizes, rejection of hostile input, the device's user data.
//!
//! The golden (the exact bytes) is `tests/lan_golden.rs`, watched by `cargo xtask
//! protocol-check` like the snapshots.

use game_protocol::{
    CONNECT_TOKEN_LEN, ConnectTokenBytes, DeviceId, LanWireError, MAX_ACCESS_CODE, MAX_REPLY_LEN,
    MAX_REQUEST_LEN, PROTOCOL_VERSION, TokenRefusal, TokenReply, TokenRequest, USER_DATA_LEN,
    decode_reply, decode_request, device_from_user_data, device_user_data, encode_reply,
    encode_request,
};
use proptest::prelude::*;

fn refusal() -> impl Strategy<Value = TokenRefusal> {
    prop_oneof![
        Just(TokenRefusal::WrongCode),
        Just(TokenRefusal::TooManyAttempts),
        Just(TokenRefusal::OtherVersion),
        Just(TokenRefusal::Full),
        Just(TokenRefusal::InvalidDevice),
    ]
}

fn token(fill: u8) -> ConnectTokenBytes {
    ConnectTokenBytes::new([fill; CONNECT_TOKEN_LEN])
}

proptest! {
    #[test]
    fn requests_round_trip_within_their_bound(
        code in 0..=MAX_ACCESS_CODE,
        device in any::<[u8; 16]>(),
        version in prop_oneof![any::<u32>(), Just(u32::MAX)],
    ) {
        let mut request = TokenRequest::new(code, DeviceId(device));
        let bytes = encode_request(&request).unwrap();
        prop_assert!(bytes.len() <= MAX_REQUEST_LEN);
        prop_assert_eq!(decode_request(&bytes).unwrap(), request);
        // Another version's: named, whatever its number.
        request.protocol_version = version;
        let bytes = encode_request(&request).unwrap();
        prop_assert!(bytes.len() <= MAX_REQUEST_LEN);
        if version != PROTOCOL_VERSION {
            prop_assert_eq!(decode_request(&bytes), Err(LanWireError::OtherVersion(version)));
        }
    }

    #[test]
    fn replies_round_trip_within_their_bound(fill in any::<u8>(), why in refusal()) {
        for reply in [TokenReply::Token(token(fill)), TokenReply::Refused(why)] {
            let bytes = encode_reply(&reply).unwrap();
            prop_assert!(bytes.len() <= MAX_REPLY_LEN);
            prop_assert_eq!(decode_reply(&bytes).unwrap(), reply);
        }
    }

    /// Whatever arrives, decoding returns, never panics: within the request bound (past it is
    /// refused before postcard), behind the magic (so postcard reads the fields), and up to the
    /// reply bound.
    #[test]
    fn any_bytes_decode_or_fail_cleanly(
        short in prop::collection::vec(any::<u8>(), 0..=MAX_REQUEST_LEN),
        long in prop::collection::vec(any::<u8>(), 0..2200),
    ) {
        let _ = decode_request(&short);
        let mut behind_magic = b"VXLN".to_vec();
        behind_magic.extend_from_slice(&short);
        behind_magic.truncate(MAX_REQUEST_LEN);
        let _ = decode_request(&behind_magic);
        let _ = decode_reply(&long);
    }

    #[test]
    fn a_device_survives_its_user_data(device in any::<[u8; 16]>()) {
        let named = device_from_user_data(&device_user_data(DeviceId(device)));
        if device == [0; 16] {
            prop_assert!(named.is_none());
        } else {
            prop_assert_eq!(named, Some(DeviceId(device)));
        }
    }
}

#[test]
fn hostile_requests_are_refused() {
    let good = encode_request(&TokenRequest::new(42, DeviceId([1; 16]))).unwrap();
    // Truncated.
    assert!(decode_request(&good[..good.len() - 1]).is_err());
    // Trailing bytes.
    let mut longer = good.clone();
    longer.push(0);
    assert!(matches!(
        decode_request(&longer),
        Err(LanWireError::Trailing(1))
    ));
    // Another game's bytes.
    let mut other = good.clone();
    other[0] = b'X';
    assert_eq!(decode_request(&other), Err(LanWireError::WrongMagic));
    // A code past six digits.
    let mut request = TokenRequest::new(0, DeviceId([1; 16]));
    request.access_code = u32::MAX;
    let bytes = encode_request(&request).unwrap();
    assert!(
        bytes.len() <= MAX_REQUEST_LEN,
        "the largest request: {}",
        bytes.len()
    );
    assert_eq!(decode_request(&bytes), Err(LanWireError::CodeOutOfRange));
    // Past the frame bound, before decoding.
    assert!(matches!(
        decode_request(&[0; MAX_REQUEST_LEN + 1]),
        Err(LanWireError::TooLong { .. })
    ));
}

/// Another version is read from the head alone, whatever follows it. Failed before: a longer
/// request was `Trailing`, which the host answered as a wrong code.
#[test]
fn another_version_is_read_from_the_head_alone() {
    let good = encode_request(&TokenRequest::new(42, DeviceId([1; 16]))).unwrap();
    let head = |version: u32| postcard::to_stdvec(&(*b"VXLN", version)).unwrap();
    assert!(good.starts_with(&head(PROTOCOL_VERSION)));
    let mut later = head(PROTOCOL_VERSION + 1);
    later.extend_from_slice(&[0xff; 40]);
    let short = head(PROTOCOL_VERSION + 1);
    for bytes in [later, short] {
        assert_eq!(
            decode_request(&bytes),
            Err(LanWireError::OtherVersion(PROTOCOL_VERSION + 1))
        );
    }
}

#[test]
fn hostile_replies_are_refused() {
    // A token of the wrong length.
    let mut short = vec![0, 0x80, 0x10];
    short.extend(std::iter::repeat_n(7, CONNECT_TOKEN_LEN - 1));
    assert!(decode_reply(&short).is_err());
    // An unknown variant and an unknown refusal.
    assert!(decode_reply(&[2]).is_err());
    assert!(decode_reply(&[1, 9]).is_err());
    assert!(matches!(
        decode_reply(&vec![0; MAX_REPLY_LEN + 1]),
        Err(LanWireError::TooLong { .. })
    ));
}

#[test]
fn user_data_naming_no_device_is_refused() {
    let mut data = device_user_data(DeviceId([5; 16]));
    assert_eq!(device_from_user_data(&data), Some(DeviceId([5; 16])));
    // Anything written after the device.
    data[USER_DATA_LEN - 1] = 1;
    assert_eq!(device_from_user_data(&data), None);
    // Another layout (a dev client's token: all zero).
    assert_eq!(device_from_user_data(&[0; USER_DATA_LEN]), None);
}

#[test]
fn ids_never_show_in_logs() {
    assert_eq!(format!("{:?}", DeviceId([9; 16])), "DeviceId(..)");
    let request = format!("{:?}", TokenRequest::new(654_321, DeviceId([9; 16])));
    assert!(!request.contains("654321"), "{request}");
    assert_eq!(format!("{:?}", token(3)), "ConnectTokenBytes(..)");
}
