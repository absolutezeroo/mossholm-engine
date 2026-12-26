//! The golden bytes of the look on the wire (ADR 0043 amendment of 2026-12-21): watched by
//! `cargo xtask protocol-check` like the snapshot folders, so any change of these bytes needs a
//! `PROTOCOL_VERSION` bump and a changelog entry, and the owner reviews it in the diff.
//! Nothing else goes in this file (a new test elsewhere is not a format change).

#[path = "support/wire.rs"]
mod wire;

use game_protocol::{Appearance, BoundedList, ClientIntent, ColorChoice, LayerChoice, LookName};
use wire::hex;

#[expect(clippy::unwrap_used, reason = "a test helper: the values are valid")]
fn name(text: &str) -> LookName {
    LookName::new(text).unwrap()
}

#[test]
fn golden_wire_format() {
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
    // `ClientIntent` variant 4; the shape "slim" (length 4, then bytes); one layer, "hair"
    // wearing "hair/long"; one colour, "hair" at entry 3; one part, "my_mod:wings".
    assert_eq!(
        hex(&ClientIntent::SetAppearance(look)),
        "04 04 73 6c 69 6d 01 04 68 61 69 72 09 68 61 69 72 2f 6c 6f 6e 67 01 04 68 61 69 72 03 \
         01 0c 6d 79 5f 6d 6f 64 3a 77 69 6e 67 73"
    );
}
