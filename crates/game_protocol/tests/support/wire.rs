//! What the wire format tests share: a message's postcard bytes, and the same bytes as the
//! golden snapshots print them. Included by each test with
//! `#[path = "support/wire.rs"] mod wire;` (a file directly in `tests/` would be a test of its
//! own).

use serde::Serialize;

/// `msg` encoded with postcard, as the wire carries it.
#[expect(
    clippy::unwrap_used,
    reason = "test helper outside #[test]: encoding into a Vec cannot fail"
)]
pub fn encode<T: Serialize>(msg: &T) -> Vec<u8> {
    postcard::to_stdvec(msg).unwrap()
}

/// `msg`'s bytes in hexadecimal, separated by spaces (the golden snapshots' format).
pub fn hex<T: Serialize>(msg: &T) -> String {
    let hex: Vec<String> = encode(msg).iter().map(|b| format!("{b:02x}")).collect();
    hex.join(" ")
}
