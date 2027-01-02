//! Wire format tests for the far view (ADR 0046): `FarToClient` and the two `ClientIntent`
//! variants it adds; round trip, golden bytes, maximum size, rejection.

#[path = "support/wire.rs"]
mod wire;

use game_protocol::{
    ClientIntent, FAR_VIEW_MAX, FarToClient, MAX_TILE_PAYLOAD_LEN, TilePayload,
    TilePayloadTooLarge, WireTileKey,
};
use game_voxel::{
    BlockId, SurfaceTile, Top,
    far::{MAX_TILE_LEVEL, MIN_TILE_LEVEL, TileKey},
};
use proptest::prelude::*;
use wire::{encode, hex};

/// Largest encoded `FarToClient`: variant (1) + key (1 + 3 + 3) + revision varint (5) + payload
/// length varint (2) + the payload.
const MAX_ENCODED_SIZE: usize = 1 + 7 + 5 + 2 + MAX_TILE_PAYLOAD_LEN;

#[expect(clippy::unwrap_used, reason = "test helper: the key is in the world")]
fn key(level: u8, x: i32, z: i32) -> WireTileKey {
    TileKey::new(level, x, z).unwrap().into()
}

#[expect(
    clippy::unwrap_used,
    reason = "test helper: the length is checked by the caller"
)]
fn payload(bytes: Vec<u8>) -> TilePayload {
    TilePayload::try_from(bytes).unwrap()
}

fn wire_key() -> impl Strategy<Value = WireTileKey> {
    (MIN_TILE_LEVEL..=MAX_TILE_LEVEL).prop_flat_map(|level| {
        let tiles = 1024_i32 >> (level - 1);
        (Just(level), -tiles / 2..tiles / 2, -tiles / 2..tiles / 2)
            .prop_map(|(level, x, z)| key(level, x, z))
    })
}

fn far_message() -> impl Strategy<Value = FarToClient> {
    prop_oneof![
        (
            wire_key(),
            any::<u32>(),
            prop::collection::vec(any::<u8>(), 0..64)
        )
            .prop_map(|(key, revision, bytes)| FarToClient::Tile {
                key,
                revision,
                payload: payload(bytes),
            }),
        wire_key().prop_map(|key| FarToClient::TileUnload { key }),
        any::<u8>().prop_map(|chunks| FarToClient::FarView { chunks }),
        any::<u32>().prop_map(|epoch| FarToClient::EnterRealm { epoch }),
    ]
}

proptest! {
    #[test]
    fn far_messages_round_trip(message in far_message()) {
        let bytes = encode(&message);
        prop_assert!(bytes.len() <= MAX_ENCODED_SIZE);
        prop_assert_eq!(postcard::from_bytes::<FarToClient>(&bytes).unwrap(), message);
    }

    /// Every tile key the world holds round-trips; none outside it decodes.
    #[test]
    fn keys_outside_the_world_or_the_levels_are_refused(level in 0_u8..8, x in any::<i16>(), z in any::<i16>()) {
        let bytes = encode(&(1_u8, level, x, z));
        let decoded = postcard::from_bytes::<FarToClient>(&bytes).ok();
        let valid = TileKey::new(level, i32::from(x), i32::from(z));
        prop_assert_eq!(
            decoded.map(|m| match m {
                FarToClient::TileUnload { key } => key.key(),
                _ => unreachable!(),
            }),
            valid
        );
    }

    /// Arbitrary bytes never panic.
    #[test]
    fn arbitrary_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..256)) {
        let _ = postcard::from_bytes::<FarToClient>(&bytes);
    }
}

/// The largest message: a payload at the bound encodes within `MAX_ENCODED_SIZE`; one byte
/// more is refused at construction and at decode.
#[test]
fn the_payload_is_bounded() {
    let largest = FarToClient::Tile {
        key: key(1, -512, 511),
        revision: u32::MAX,
        payload: payload(vec![7; MAX_TILE_PAYLOAD_LEN]),
    };
    assert!(encode(&largest).len() <= MAX_ENCODED_SIZE);
    assert_eq!(
        TilePayload::try_from(vec![0; MAX_TILE_PAYLOAD_LEN + 1]),
        Err(TilePayloadTooLarge {
            len: MAX_TILE_PAYLOAD_LEN + 1
        })
    );
    // Hand-built: the same message with one payload byte more.
    let mut bytes = encode(&FarToClient::Tile {
        key: key(1, 0, 0),
        revision: 0,
        payload: payload(vec![1; MAX_TILE_PAYLOAD_LEN]),
    });
    let len = MAX_TILE_PAYLOAD_LEN + 1;
    // Variant, key (level, x, z: one byte each at 0), revision: then the length varint.
    bytes.splice(5..7, [((len & 0x7f) | 0x80) as u8, (len >> 7) as u8]);
    bytes.push(1);
    assert!(postcard::from_bytes::<FarToClient>(&bytes).is_err());
}

/// A real tile's compressed bytes fit and come back whole.
#[test]
fn a_real_tile_travels_whole() {
    let tile = SurfaceTile::from_fn(|x, z| Top {
        height: i16::try_from(x * 3 + z).unwrap_or(0),
        block: BlockId(u16::try_from(x % 5).unwrap_or(0)),
    });
    let message = FarToClient::Tile {
        key: key(2, -3, 4),
        revision: 9,
        payload: payload(tile.encode_compressed().unwrap()),
    };
    let decoded = postcard::from_bytes::<FarToClient>(&encode(&message)).unwrap();
    let FarToClient::Tile { payload, .. } = decoded else {
        panic!("a tile");
    };
    assert_eq!(SurfaceTile::decode_compressed(payload.as_bytes()), Ok(tile));
}

/// The client's far view request and tile acks: a byte and a varint.
#[test]
fn the_far_view_intents_are_small() {
    assert_eq!(
        encode(&ClientIntent::SetFarView {
            chunks: FAR_VIEW_MAX
        })
        .len(),
        2
    );
    assert!(encode(&ClientIntent::TileAck { count: u16::MAX }).len() <= 4);
}

/// Golden bytes: if this snapshot changes, the wire format changed. Bump PROTOCOL_VERSION,
/// add a PROTOCOL_CHANGELOG.md entry, and have a human review the snapshot.
#[test]
fn golden_wire_format() {
    let far = [
        (
            "tile level 1 at (-3, 2), revision 5, three bytes",
            FarToClient::Tile {
                key: key(1, -3, 2),
                revision: 5,
                payload: payload(vec![1, 2, 3]),
            },
        ),
        (
            "unload level 4 at (63, -64)",
            FarToClient::TileUnload {
                key: key(4, 63, -64),
            },
        ),
        ("far view 64", FarToClient::FarView { chunks: 64 }),
        (
            "the land of the epoch 300 from here on",
            FarToClient::EnterRealm { epoch: 300 },
        ),
    ];
    let intents = [
        ("set far view 128", ClientIntent::SetFarView { chunks: 128 }),
        ("tile ack 300", ClientIntent::TileAck { count: 300 }),
    ];
    let dump: String = far
        .iter()
        .map(|(name, msg)| format!("{name}: {}\n", hex(msg)))
        .chain(
            intents
                .iter()
                .map(|(name, msg)| format!("{name}: {}\n", hex(msg))),
        )
        .collect();
    insta::assert_snapshot!(dump);
}
