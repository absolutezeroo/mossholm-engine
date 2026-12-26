//! The look on the wire (ADR 0043 amendment of 2026-12-21): round trips, every bound refused at
//! decode, and the largest look under the 1,200-byte budget.

#[path = "support/wire.rs"]
#[expect(
    dead_code,
    reason = "these tests use `encode` only; `hex` is for the goldens"
)]
mod wire;

use game_protocol::{
    Appearance, BoundedList, ClientIntent, ColorChoice, LayerChoice, LookName, MAX_LOOK_COLORS,
    MAX_LOOK_LAYERS, MAX_LOOK_NAME_BYTES,
};
use proptest::prelude::*;
use wire::encode;

/// The largest `SetAppearance`: the variant byte, then every name at its longest (a one-byte
/// length and 32 bytes), every list full (a one-byte count).
const MAX_SET_APPEARANCE_SIZE: usize =
    1 + 33 + 1 + MAX_LOOK_LAYERS * (33 + 33) + 1 + MAX_LOOK_COLORS * (33 + 1);

#[expect(clippy::unwrap_used, reason = "a test helper: the values are valid")]
fn name(text: &str) -> LookName {
    LookName::new(text).unwrap()
}

fn names() -> impl Strategy<Value = LookName> {
    "[a-z0-9_/:]{1,32}".prop_map(|s| name(&s))
}

#[expect(clippy::unwrap_used, reason = "a test helper: the values are valid")]
fn appearances() -> impl Strategy<Value = Appearance> {
    (
        names(),
        prop::collection::vec((names(), names()), 0..=MAX_LOOK_LAYERS),
        prop::collection::vec((names(), any::<u8>()), 0..=MAX_LOOK_COLORS),
    )
        .prop_map(|(shape, layers, colors)| Appearance {
            shape,
            layers: BoundedList::new(
                layers
                    .into_iter()
                    .map(|(category, layer)| LayerChoice { category, layer })
                    .collect(),
            )
            .unwrap(),
            colors: BoundedList::new(
                colors
                    .into_iter()
                    .map(|(channel, entry)| ColorChoice { channel, entry })
                    .collect(),
            )
            .unwrap(),
        })
}

proptest! {
    #[test]
    fn appearances_round_trip(look in appearances()) {
        let message = ClientIntent::SetAppearance(look);
        let bytes = encode(&message);
        prop_assert!(bytes.len() <= MAX_SET_APPEARANCE_SIZE);
        prop_assert_eq!(postcard::from_bytes::<ClientIntent>(&bytes).unwrap(), message);
    }

    /// Any bytes after the variant decode to a bounded look or fail, never a panic.
    #[test]
    fn any_bytes_are_a_bounded_look_or_an_error(bytes in prop::collection::vec(any::<u8>(), 0..1300)) {
        let mut message = vec![4];
        message.extend(bytes);
        if let Ok(ClientIntent::SetAppearance(look)) = postcard::from_bytes::<ClientIntent>(&message) {
            prop_assert!(look.layers.as_slice().len() <= MAX_LOOK_LAYERS);
            prop_assert!(look.colors.as_slice().len() <= MAX_LOOK_COLORS);
        }
    }
}

#[test]
fn a_name_is_one_to_32_bytes_of_lowercase_digits_underscore_slash_and_colon() {
    assert!(LookName::new("hair/long_2").is_some());
    assert!(LookName::new("mypack:hair/long").is_some());
    assert!(LookName::new(&"a".repeat(MAX_LOOK_NAME_BYTES)).is_some());
    for bad in [
        "",
        "Hair",
        "hair long",
        "hair-long",
        "é",
        "../x\u{0}",
        &"a".repeat(33),
    ] {
        assert_eq!(LookName::new(bad), None, "{bad:?}");
    }
}

/// The same bytes a valid look encodes to, with one name changed by hand, are refused.
#[test]
fn a_bad_name_or_a_list_past_its_bound_is_refused_at_decode() {
    let decode = |bytes: &[u8]| postcard::from_bytes::<ClientIntent>(bytes);
    // Shape "Slim" (an upper-case byte), no layer, no colour.
    assert!(decode(&[4, 4, b'S', b'l', b'i', b'm', 0, 0]).is_err());
    // Shape of 33 bytes.
    let mut long = vec![4, 33];
    long.extend([b'a'; 33]);
    long.extend([0, 0]);
    assert!(decode(&long).is_err());
    // An empty shape name.
    assert!(decode(&[4, 0, 0, 0]).is_err());
    // Nine layers declared: refused on the count, before reading them.
    assert!(decode(&[4, 1, b's', 9]).is_err());
    // Seventeen colours declared.
    assert!(decode(&[4, 1, b's', 0, 17]).is_err());
    // Truncated: a layer count of 1 and nothing after.
    assert!(decode(&[4, 1, b's', 1]).is_err());
    // The smallest valid look: shape "s", nothing else.
    assert!(decode(&[4, 1, b's', 0, 0]).is_ok());
}

#[test]
fn the_largest_look_fits_the_message_budget() {
    let long = |c: char| name(&c.to_string().repeat(MAX_LOOK_NAME_BYTES));
    let look = Appearance {
        shape: long('s'),
        layers: BoundedList::new(
            (0..MAX_LOOK_LAYERS)
                .map(|_| LayerChoice {
                    category: long('c'),
                    layer: long('l'),
                })
                .collect(),
        )
        .unwrap(),
        colors: BoundedList::new(
            (0..MAX_LOOK_COLORS)
                .map(|_| ColorChoice {
                    channel: long('h'),
                    entry: u8::MAX,
                })
                .collect(),
        )
        .unwrap(),
    };
    let bytes = encode(&ClientIntent::SetAppearance(look));
    assert_eq!(bytes.len(), MAX_SET_APPEARANCE_SIZE);
    const { assert!(MAX_SET_APPEARANCE_SIZE < 1200) };
}
