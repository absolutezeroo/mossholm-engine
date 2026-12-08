# Code templates: network messages

These are sketches to adapt. The project type names are the ones planned in `docs/ARCHITECTURE.md`. The lightyear and proptest/insta APIs must be checked in the local docs (`cargo doc --open`) at the versions in `Cargo.toml`.

## Contents

1. Message variant and bounded type
2. Panic-free decoding
3. Tests: round trip, golden, size, rejection
4. Fuzz target
5. Server handler skeleton

## 1. Message variant and bounded type

```rust
/// Client -> server messages. ADD VARIANTS AT THE END ONLY (postcard encodes the index).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ClientMessage {
    Hello { protocol_version: u32 },          // index 0: never move
    Chat(ChatLine),                           // index 1
    /// Intent: break a block. Reliable ordered channel. The server checks reach,
    /// line of sight, tool, cooldown and rate.
    BreakBlock { pos: BlockPos, tool_slot: u8 }, // index 2 (new: bump PROTOCOL_VERSION)
}

/// Bounded UTF-8 string: deserialization rejects > N bytes.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct BoundedString<const N: usize>(String);

impl<'de, const N: usize> serde::Deserialize<'de> for BoundedString<N> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        if s.len() > N {
            return Err(serde::de::Error::custom("string too long"));
        }
        Ok(Self(s))
    }
}
```

Note: deserializing a `String` allocates before checking. For large fields, prefer a type that reads the length (varint) first and compares it to the bound. The packet size must also be capped upstream (the network library or the decoder).

## 2. Panic-free decoding

```rust
#[derive(Debug, thiserror::Error)]
pub enum DecodeError {
    #[error("packet too large: {got} bytes (max {max})")]
    TooLarge { max: usize, got: usize },
    #[error("invalid format: {0}")]
    Format(#[from] postcard::Error),
}

pub const MAX_CLIENT_PACKET: usize = 1200;

pub fn decode_client(bytes: &[u8]) -> Result<ClientMessage, DecodeError> {
    if bytes.len() > MAX_CLIENT_PACKET {
        return Err(DecodeError::TooLarge { max: MAX_CLIENT_PACKET, got: bytes.len() });
    }
    Ok(postcard::from_bytes(bytes)?)
}
```

## 3. Tests

```rust
// crates/game_protocol/tests/client_message.rs
use proptest::prelude::*;

proptest! {
    #[test]
    fn break_block_roundtrip(x in any::<i32>(), y in any::<i32>(), z in any::<i32>(), slot in any::<u8>()) {
        let msg = ClientMessage::BreakBlock { pos: BlockPos::new(x, y, z), tool_slot: slot };
        let bytes = postcard::to_stdvec(&msg).unwrap();
        prop_assert_eq!(decode_client(&bytes).unwrap(), msg);
    }
}

/// Golden: if this snapshot changes, the wire format has changed -> bump PROTOCOL_VERSION.
#[test]
fn break_block_wire_format() {
    let msg = ClientMessage::BreakBlock { pos: BlockPos::new(-1, 64, 1000), tool_slot: 3 };
    insta::assert_snapshot!(hex(&postcard::to_stdvec(&msg).unwrap()));
}

#[test]
fn largest_chat_fits_in_one_datagram() {
    let msg = ClientMessage::Chat(ChatLine::max_size_for_tests());
    assert!(postcard::to_stdvec(&msg).unwrap().len() <= MAX_CLIENT_PACKET);
}

#[test]
fn truncated_input_is_an_error_not_a_panic() {
    let bytes = postcard::to_stdvec(&ClientMessage::Hello { protocol_version: 1 }).unwrap();
    for cut in 0..bytes.len() {
        let _ = decode_client(&bytes[..cut]); // must never panic
    }
}

fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" ") }
```

## 4. Fuzz target

The `fuzz/` folder is created once with `cargo +nightly fuzz init` at the root. It is already excluded from the workspace in `Cargo.toml`.

```rust
// fuzz/fuzz_targets/decode_client_message.rs
#![no_main]
libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    let _ = game_protocol::decode_client(data);
});
```

## 5. Server handler skeleton

```rust
fn handle_break_block(
    mut inbox: /* messages received during the tick: game_net API */,
    sessions: Res<Sessions>,
    mut limiter: ResMut<RateLimiter>,
    world: Res<VoxelWorld>,
    players: Query<(&SimPosition, &Inventory)>,
    mut rejects: ResMut<RejectCounters>,
) -> Result {
    for (conn, msg) in inbox.drain() {
        let ClientMessage::BreakBlock { pos, tool_slot } = msg else { continue };
        let Some(player) = sessions.player_for(conn) else { continue };      // never the id supplied by the client
        if !limiter.allow(conn, MessageKind::BreakBlock) { rejects.inc(Reject::RateLimited); continue; }
        let Ok((p, inv)) = players.get(player.entity) else { continue };
        if p.eye().distance_squared(pos.center()) > MAX_REACH_SQ { rejects.inc(Reject::OutOfReach); continue; }
        // … line of sight, tool in the slot, cooldown in ticks, zone permission …
        // effect through the normal game_sim path / block edit queue
    }
    Ok(())
}
```
