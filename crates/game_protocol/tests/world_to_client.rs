//! Wire format tests for `WorldToClient`: round-trip, golden bytes, maximum size, rejection.

#[path = "support/wire.rs"]
mod wire;

use game_protocol::{
    ChunkPayload, EncodedChunk, MAX_CHUNK_PAYLOAD_LEN, PayloadTooLarge, SkyMask, WorldToClient,
};
use game_voxel::{BlockId, ChunkPos, ChunkRevision, ChunkStorage};
use proptest::prelude::*;
use serde::Serialize;
use wire::{encode, hex};

/// Largest encoded message: variant (1) + 3 × i32 varint (5 each) + u32 varint (5) +
/// payload variant (1) + length varint of 65 825 (3) + 65 825 bytes, then the second layer
/// (step M4): option tag (1) and a payload as large, then the sky (ADR 0042 step L5): its
/// variant (1) and 32 × u32 varint (5 each).
const MAX_ENCODED_SIZE: usize = 1
    + 15
    + 5
    + (1 + 3 + MAX_CHUNK_PAYLOAD_LEN)
    + (1 + 1 + 3 + MAX_CHUNK_PAYLOAD_LEN)
    + (1 + 32 * 5);

#[expect(
    clippy::unwrap_used,
    reason = "test helper outside #[test]: the length is checked by the caller"
)]
fn encoded(bytes: Vec<u8>) -> ChunkPayload {
    ChunkPayload::Encoded(EncodedChunk::try_from(bytes).unwrap())
}

fn chunk_pos() -> impl Strategy<Value = ChunkPos> {
    (any::<i32>(), any::<i32>(), any::<i32>()).prop_map(|(x, y, z)| ChunkPos { x, y, z })
}

fn sky() -> impl Strategy<Value = SkyMask> {
    prop_oneof![
        Just(SkyMask::Open),
        Just(SkyMask::Closed),
        any::<[u32; 32]>().prop_map(SkyMask::Columns),
    ]
}

fn message() -> impl Strategy<Value = WorldToClient> {
    let payload = prop_oneof![
        any::<u16>().prop_map(|b| ChunkPayload::Uniform(BlockId(b))),
        proptest::collection::vec(any::<u8>(), 0..512).prop_map(encoded),
    ];
    let parts = proptest::option::of(prop_oneof![
        any::<u16>().prop_map(|b| ChunkPayload::Uniform(BlockId(b))),
        proptest::collection::vec(any::<u8>(), 0..512).prop_map(encoded),
    ]);
    prop_oneof![
        (chunk_pos(), any::<u32>(), payload, parts, sky()).prop_map(
            |(pos, rev, payload, parts, sky)| {
                WorldToClient::ChunkData {
                    pos,
                    revision: ChunkRevision(rev),
                    payload,
                    parts,
                    sky,
                }
            }
        ),
        chunk_pos().prop_map(|pos| WorldToClient::ChunkUnload { pos }),
        (chunk_pos(), sky()).prop_map(|(pos, sky)| WorldToClient::SkyChanged { pos, sky }),
    ]
}

proptest! {
    /// Every value survives the round trip and fits in `MAX_ENCODED_SIZE` bytes.
    #[test]
    fn roundtrip(msg in message()) {
        let bytes = encode(&msg);
        prop_assert!(bytes.len() <= MAX_ENCODED_SIZE);
        prop_assert_eq!(postcard::from_bytes::<WorldToClient>(&bytes).unwrap(), msg);
    }
}

fn max_chunk_data(payload: ChunkPayload, parts: Option<ChunkPayload>) -> WorldToClient {
    WorldToClient::ChunkData {
        pos: ChunkPos {
            x: i32::MIN,
            y: i32::MIN,
            z: i32::MIN,
        },
        revision: ChunkRevision(u32::MAX),
        payload,
        parts,
        sky: SkyMask::Columns([u32::MAX - 1; 32]),
    }
}

#[test]
fn largest_message_round_trips_at_max_size() {
    let msg = max_chunk_data(
        encoded(vec![0xab; MAX_CHUNK_PAYLOAD_LEN]),
        Some(encoded(vec![0xcd; MAX_CHUNK_PAYLOAD_LEN])),
    );
    let bytes = encode(&msg);
    assert_eq!(bytes.len(), MAX_ENCODED_SIZE);
    assert_eq!(postcard::from_bytes::<WorldToClient>(&bytes).unwrap(), msg);
}

#[test]
fn oversized_payload_cannot_be_built() {
    assert_eq!(
        EncodedChunk::try_from(vec![0; MAX_CHUNK_PAYLOAD_LEN + 1]),
        Err(PayloadTooLarge {
            len: MAX_CHUNK_PAYLOAD_LEN + 1
        })
    );
}

/// Same layout as `WorldToClient`, but with an unbounded payload: lets a test forge what a
/// hostile or buggy sender could put on the wire.
#[derive(Serialize)]
enum RawWorldToClient {
    ChunkData {
        pos: ChunkPos,
        revision: ChunkRevision,
        payload: RawPayload,
        parts: Option<RawPayload>,
        sky: SkyMask,
    },
}

#[derive(Serialize)]
enum RawPayload {
    #[expect(dead_code, reason = "only here to keep the variant index of `Encoded`")]
    Uniform(BlockId),
    Encoded(Vec<u8>),
}

fn raw_chunk_data(len: usize) -> Vec<u8> {
    encode(&RawWorldToClient::ChunkData {
        pos: ChunkPos { x: -1, y: 2, z: -3 },
        revision: ChunkRevision(9),
        payload: RawPayload::Encoded(vec![0x5a; len]),
        parts: None,
        sky: SkyMask::Open,
    })
}

/// A chunk whose second layer (step M4) is `len` bytes long, the blocks one byte.
fn raw_chunk_data_with_parts(len: usize) -> Vec<u8> {
    encode(&RawWorldToClient::ChunkData {
        pos: ChunkPos { x: -1, y: 2, z: -3 },
        revision: ChunkRevision(9),
        payload: RawPayload::Encoded(vec![1]),
        parts: Some(RawPayload::Encoded(vec![0x5a; len])),
        sky: SkyMask::Open,
    })
}

#[test]
fn forged_layout_matches_the_real_one() {
    let real = WorldToClient::ChunkData {
        pos: ChunkPos { x: -1, y: 2, z: -3 },
        revision: ChunkRevision(9),
        payload: encoded(vec![0x5a; MAX_CHUNK_PAYLOAD_LEN]),
        parts: None,
        sky: SkyMask::Open,
    };
    assert_eq!(raw_chunk_data(MAX_CHUNK_PAYLOAD_LEN), encode(&real));
}

#[test]
fn payload_over_the_bound_is_rejected() {
    let bytes = raw_chunk_data(MAX_CHUNK_PAYLOAD_LEN + 1);
    // The bound rejects it (a custom serde error), not some unrelated layout error.
    assert_eq!(
        postcard::from_bytes::<WorldToClient>(&bytes),
        Err(postcard::Error::SerdeDeCustom)
    );
}

/// Step M4: the second layer is bounded like the blocks.
#[test]
fn a_second_layer_over_the_bound_is_rejected() {
    let at_bound = raw_chunk_data_with_parts(MAX_CHUNK_PAYLOAD_LEN);
    assert!(postcard::from_bytes::<WorldToClient>(&at_bound).is_ok());
    assert_eq!(
        postcard::from_bytes::<WorldToClient>(&raw_chunk_data_with_parts(
            MAX_CHUNK_PAYLOAD_LEN + 1
        )),
        Err(postcard::Error::SerdeDeCustom)
    );
}

#[test]
fn huge_declared_length_is_rejected_without_allocating() {
    // ChunkData, pos (0, 0, 0), revision 0, Encoded, length near u64::MAX, then 3 bytes.
    let mut bytes = vec![0, 0, 0, 0, 0, 1];
    bytes.extend([0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01]);
    bytes.extend([1, 2, 3]);
    assert!(postcard::from_bytes::<WorldToClient>(&bytes).is_err());
}

#[test]
fn declared_length_past_the_input_is_rejected() {
    // ChunkData, pos (0, 0, 0), revision 0, Encoded, length 1000, then only 3 bytes.
    let bytes = [0, 0, 0, 0, 0, 1, 0xe8, 0x07, 1, 2, 3];
    assert!(postcard::from_bytes::<WorldToClient>(&bytes).is_err());
}

#[test]
fn truncated_message_is_an_error_not_a_panic() {
    let bytes = encode(&max_chunk_data(
        encoded(vec![7; 40]),
        Some(ChunkPayload::Uniform(BlockId(9))),
    ));
    for cut in 0..bytes.len() {
        assert!(postcard::from_bytes::<WorldToClient>(&bytes[..cut]).is_err());
    }
}

#[test]
fn unknown_variants_are_rejected() {
    // WorldToClient variant 9 does not exist (2, 3, 4 and 7, `CellChanged` since step M4:
    // `tests/edit_messages.rs`; 5 is `CommandReply`, protocol v12, and 6 `CommandNames`,
    // v13: `tests/command_messages.rs`; 8 `SkyChanged`, ADR 0042 step L5).
    assert!(postcard::from_bytes::<WorldToClient>(&[9, 0, 0, 0, 0, 0, 0, 0]).is_err());
    // A sky mask of variant 3 does not exist (after a uniform chunk without a second layer).
    assert!(postcard::from_bytes::<WorldToClient>(&[0, 0, 0, 0, 0, 0, 0, 0, 3]).is_err());
    // ChunkData whose second layer has option tag 2 (neither `None` nor `Some`).
    assert!(postcard::from_bytes::<WorldToClient>(&[0, 0, 0, 0, 0, 0, 0, 2]).is_err());
    // ChunkPayload variant 2 does not exist.
    assert!(postcard::from_bytes::<WorldToClient>(&[0, 0, 0, 0, 0, 2, 0]).is_err());
}

/// Golden bytes: if this snapshot changes, the wire format changed. Bump PROTOCOL_VERSION,
/// add a PROTOCOL_CHANGELOG.md entry, and have a human review the snapshot.
#[test]
fn golden_wire_format() {
    let cases = [
        (
            "uniform air at origin",
            WorldToClient::ChunkData {
                pos: ChunkPos::default(),
                revision: ChunkRevision(0),
                payload: ChunkPayload::Uniform(BlockId::AIR),
                parts: None,
                sky: SkyMask::Open,
            },
        ),
        (
            "uniform block 300 at negative pos",
            WorldToClient::ChunkData {
                pos: ChunkPos {
                    x: -1,
                    y: -16,
                    z: 1023,
                },
                revision: ChunkRevision(200),
                payload: ChunkPayload::Uniform(BlockId(300)),
                parts: None,
                sky: SkyMask::Closed,
            },
        ),
        (
            "encoded uniform chunk",
            WorldToClient::ChunkData {
                pos: ChunkPos { x: 2, y: 0, z: -2 },
                revision: ChunkRevision(1),
                payload: encoded(ChunkStorage::Uniform(BlockId(5)).encode()),
                parts: None,
                sky: SkyMask::Open,
            },
        ),
        (
            "uniform block 4 with a uniform second layer of block 8",
            WorldToClient::ChunkData {
                pos: ChunkPos { x: 0, y: 1, z: 0 },
                revision: ChunkRevision(3),
                payload: ChunkPayload::Uniform(BlockId(4)),
                parts: Some(ChunkPayload::Uniform(BlockId(8))),
                sky: SkyMask::Columns({
                    let mut rows = [0; 32];
                    rows[0] = 1;
                    rows[31] = 0x8000_0001;
                    rows
                }),
            },
        ),
        (
            "unload",
            WorldToClient::ChunkUnload {
                pos: ChunkPos {
                    x: -1024,
                    y: 15,
                    z: 7,
                },
            },
        ),
        (
            "sky changed over (3, -1, 2): closed",
            WorldToClient::SkyChanged {
                pos: ChunkPos { x: 3, y: -1, z: 2 },
                sky: SkyMask::Closed,
            },
        ),
    ];
    let dump: String = cases
        .iter()
        .map(|(name, msg)| format!("{name}: {}\n", hex(msg)))
        .collect();
    insta::assert_snapshot!(dump);
}

/// ADR 0042 step L5: one byte when every column or none is open, the columns otherwise, and
/// back to the same columns.
#[test]
fn a_sky_mask_is_one_byte_when_even() {
    use game_voxel::ColumnMask;
    assert_eq!(SkyMask::of(ColumnMask::FULL), SkyMask::Open);
    assert_eq!(SkyMask::of(ColumnMask::EMPTY), SkyMask::Closed);
    assert_eq!(encode(&SkyMask::Open).len(), 1);
    let mut some = ColumnMask::EMPTY;
    some.insert(31, 0);
    some.insert(0, 31);
    assert_eq!(SkyMask::of(some).columns(), some);
    assert_eq!(SkyMask::Open.columns(), ColumnMask::FULL);
}
