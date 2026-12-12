//! LAN discovery announcements (step LAN-3, protocol v11): round trip, size, hostile input,
//! another version read from the head alone, and names a display could misuse.

use game_protocol::{
    ANNOUNCEMENT_MAGIC, LanAnnouncement, LanWireError, MAX_ANNOUNCED_NAME_CHARS,
    MAX_ANNOUNCEMENT_LEN, PROTOCOL_VERSION, decode_announcement, encode_announcement,
};
use proptest::prelude::*;

proptest! {
    #[test]
    fn announcements_round_trip(port in 1u16.., name in "[a-zA-Z0-9 éèàüß日本語-]{1,32}") {
        prop_assume!(!name.trim().is_empty());
        let announcement = LanAnnouncement::new(port, &name);
        let bytes = encode_announcement(&announcement).unwrap();
        prop_assert!(bytes.len() <= MAX_ANNOUNCEMENT_LEN);
        prop_assert_eq!(decode_announcement(&bytes).unwrap(), announcement);
    }

    /// Any datagram decodes to a valid announcement or a typed error, never a panic.
    #[test]
    fn any_datagram_is_an_announcement_or_an_error(
        bytes in prop::collection::vec(any::<u8>(), 0..300)
    ) {
        if let Ok(announcement) = decode_announcement(&bytes) {
            prop_assert!(announcement.port != 0);
            prop_assert!(announcement.name.chars().count() <= MAX_ANNOUNCED_NAME_CHARS);
        }
    }

    /// Behind a valid head, any bytes still never panic.
    #[test]
    fn any_body_behind_a_valid_head_is_safe(body in prop::collection::vec(any::<u8>(), 0..150)) {
        let mut bytes = postcard::to_stdvec(&(ANNOUNCEMENT_MAGIC, PROTOCOL_VERSION)).unwrap();
        bytes.extend_from_slice(&body);
        let _ = decode_announcement(&bytes);
    }
}

/// The longest name, in the widest characters, still fits.
#[test]
fn the_largest_announcement_fits() {
    let name: String = std::iter::repeat_n('\u{1F600}', MAX_ANNOUNCED_NAME_CHARS).collect();
    let bytes = encode_announcement(&LanAnnouncement::new(u16::MAX, &name)).unwrap();
    assert!(bytes.len() <= MAX_ANNOUNCEMENT_LEN, "{}", bytes.len());
}

/// A host's name is cut and cleaned before it is announced; a received one past the limit,
/// blank or with a hidden character is refused (a hostile host could fake a line on screen).
#[test]
fn names_are_cut_and_cleaned_and_bad_ones_refused() {
    let long = "x".repeat(40);
    assert_eq!(
        LanAnnouncement::new(5, &long).name.chars().count(),
        MAX_ANNOUNCED_NAME_CHARS
    );
    assert_eq!(LanAnnouncement::new(5, "a\u{202E}b\nc").name, "abc");
    for name in [long.as_str(), "a\u{202E}b", "line\nbreak", "   ", ""] {
        let hostile = LanAnnouncement {
            magic: ANNOUNCEMENT_MAGIC,
            protocol_version: PROTOCOL_VERSION,
            port: 5,
            name: name.to_owned(),
        };
        let bytes = postcard::to_stdvec(&hostile).unwrap();
        assert!(
            matches!(
                decode_announcement(&bytes),
                Err(LanWireError::Invalid(_) | LanWireError::TooLong { .. })
            ),
            "{name:?}"
        );
    }
}

#[test]
fn another_game_port_zero_and_trailing_bytes_are_refused() {
    let mut other = LanAnnouncement::new(5, "World");
    other.magic = *b"XXXX";
    assert_eq!(
        decode_announcement(&postcard::to_stdvec(&other).unwrap()),
        Err(LanWireError::WrongMagic)
    );
    let mut zero = LanAnnouncement::new(5, "World");
    zero.port = 0;
    assert!(matches!(
        decode_announcement(&postcard::to_stdvec(&zero).unwrap()),
        Err(LanWireError::Invalid(_))
    ));
    let mut bytes = encode_announcement(&LanAnnouncement::new(5, "World")).unwrap();
    bytes.push(0);
    assert_eq!(decode_announcement(&bytes), Err(LanWireError::Trailing(1)));
    assert!(matches!(
        decode_announcement(&[0; MAX_ANNOUNCEMENT_LEN + 1]),
        Err(LanWireError::TooLong { .. })
    ));
}

/// Another version is read from the head alone, whatever follows: the guest names it rather
/// than hiding the world.
#[test]
fn another_version_is_read_from_the_head_alone() {
    let mut bytes = postcard::to_stdvec(&(ANNOUNCEMENT_MAGIC, PROTOCOL_VERSION + 1)).unwrap();
    bytes.extend_from_slice(&[0xff; 20]);
    assert_eq!(
        decode_announcement(&bytes),
        Err(LanWireError::OtherVersion(PROTOCOL_VERSION + 1))
    );
}
