//! Wire format tests for the pre-game messages (protocol v9): round trip, golden bytes, sizes,
//! rejection.

#[path = "support/wire.rs"]
mod wire;

use game_protocol::{
    ASSET_PART_LEN, AssetPartBytes, AssetSet, BoundedText, MAX_ASSET_MANIFEST_LEN,
    MAX_PACK_ID_BYTES, MAX_REQUESTED_ASSETS, MAX_SNAPSHOT_COMPRESSED_LEN, MAX_SNAPSHOT_LEN,
    MAX_WORLD_PACKS, PreGameToClient, PreGameToServer, RefusalReason, RegistrySnapshot,
    SnapshotPayload, SnapshotTooLarge, WireContentHash, WorldPackIds,
};
use proptest::prelude::*;
use serde::Serialize;
use wire::{encode, hex};

/// The client's messages stay well under one packet (1,200 bytes).
const MAX_CLIENT_MESSAGE: usize = 1200;

#[expect(
    clippy::unwrap_used,
    reason = "test helper outside #[test]: the length is checked by the caller"
)]
fn payload(bytes: Vec<u8>) -> SnapshotPayload {
    SnapshotPayload::try_from(bytes).unwrap()
}

fn hash() -> impl Strategy<Value = WireContentHash> {
    any::<[u8; 32]>().prop_map(WireContentHash)
}

#[expect(
    clippy::unwrap_used,
    reason = "test helper outside #[test]: the bounds are the caller's"
)]
fn packs(ids: &[String]) -> WorldPackIds {
    WorldPackIds::new(ids.iter().map(|id| BoundedText::new(id).unwrap()).collect()).unwrap()
}

#[expect(
    clippy::unwrap_used,
    reason = "test helper outside #[test]: the length is checked by the caller"
)]
fn bounded<const MAX: usize>(bytes: Vec<u8>) -> game_protocol::BoundedBytes<MAX> {
    game_protocol::BoundedBytes::new(bytes).unwrap()
}

fn reason() -> impl Strategy<Value = RefusalReason> {
    prop_oneof![
        Just(RefusalReason::Timeout),
        Just(RefusalReason::Violation),
        Just(RefusalReason::Stopping),
        Just(RefusalReason::HashMismatch),
        Just(RefusalReason::NoIdentity),
        Just(RefusalReason::AlreadyPlaying),
        Just(RefusalReason::NotSaving),
        Just(RefusalReason::PlayerUnavailable),
        Just(RefusalReason::PlayerLoadTimeout),
    ]
}

fn to_client() -> impl Strategy<Value = PreGameToClient> {
    prop_oneof![
        (
            hash(),
            prop::collection::vec("[a-z0-9_]{1,64}", 0..8),
            proptest::option::of(hash())
        )
            .prop_map(|(content_hash, ids, assets)| {
                PreGameToClient::Announce {
                    content_hash,
                    packs: packs(&ids),
                    assets,
                }
            }),
        prop::collection::vec(any::<u8>(), 0..512)
            .prop_map(|bytes| PreGameToClient::Manifest(bounded(bytes))),
        (
            any::<u16>(),
            any::<u32>(),
            prop::collection::vec(any::<u8>(), 0..512)
        )
            .prop_map(|(file, offset, bytes)| PreGameToClient::AssetPart {
                file,
                offset,
                bytes: bounded(bytes),
            }),
        (any::<u32>(), prop::collection::vec(any::<u8>(), 0..512)).prop_map(|(len, bytes)| {
            PreGameToClient::Snapshot(RegistrySnapshot {
                decompressed_len: len,
                payload: payload(bytes),
            })
        }),
        reason().prop_map(PreGameToClient::Refused),
    ]
}

fn to_server() -> impl Strategy<Value = PreGameToServer> {
    prop_oneof![
        Just(PreGameToServer::RequestSnapshot),
        hash().prop_map(|content_hash| PreGameToServer::Ready { content_hash }),
        Just(PreGameToServer::RequestManifest),
        prop::collection::vec(any::<u16>(), 0..64)
            .prop_map(|places| PreGameToServer::RequestAssets(AssetSet::of(places))),
    ]
}

proptest! {
    #[test]
    fn server_messages_round_trip(msg in to_client()) {
        prop_assert_eq!(postcard::from_bytes::<PreGameToClient>(&encode(&msg)).unwrap(), msg);
    }

    #[test]
    fn client_messages_round_trip_and_stay_small(msg in to_server()) {
        let bytes = encode(&msg);
        prop_assert!(bytes.len() < MAX_CLIENT_MESSAGE);
        prop_assert_eq!(postcard::from_bytes::<PreGameToServer>(&bytes).unwrap(), msg);
    }

    /// Hostile bytes never panic the decoders.
    #[test]
    fn arbitrary_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..256)) {
        let _ = postcard::from_bytes::<PreGameToClient>(&bytes);
        let _ = postcard::from_bytes::<PreGameToServer>(&bytes);
    }
}

/// A request for every file there can be: variant (1), length (2), one bit a file.
#[test]
fn the_largest_client_message_stays_under_one_packet() {
    let all = AssetSet::of(0..u16::try_from(MAX_REQUESTED_ASSETS).unwrap());
    assert_eq!(all.places().count(), MAX_REQUESTED_ASSETS);
    let bytes = encode(&PreGameToServer::RequestAssets(all));
    assert_eq!(bytes.len(), 1 + 2 + MAX_REQUESTED_ASSETS / 8);
    assert!(bytes.len() < MAX_CLIENT_MESSAGE);
}

#[test]
fn a_set_of_files_names_each_place_once_and_none_past_the_most() {
    let set = AssetSet::of([9, 0, 9, 4095, 4096, u16::MAX]);
    assert_eq!(set.places().collect::<Vec<_>>(), [0, 9, 4095]);
    assert_eq!(AssetSet::default().places().count(), 0);
}

#[test]
fn the_asset_caps_are_pinned_and_checked_at_decode() {
    assert_eq!(MAX_ASSET_MANIFEST_LEN, 1 << 20);
    assert_eq!(ASSET_PART_LEN, 1 << 14);
    assert_eq!(MAX_REQUESTED_ASSETS, 4096);
    assert_eq!(AssetPartBytes::new(vec![0; ASSET_PART_LEN + 1]), None);
    // A part, then a request, each one byte past its bound.
    let part = encode(&RawToClient::AssetPart {
        file: 0,
        offset: 0,
        bytes: vec![0; ASSET_PART_LEN + 1],
    });
    assert_eq!(
        postcard::from_bytes::<PreGameToClient>(&part),
        Err(postcard::Error::SerdeDeCustom)
    );
    let mut request = vec![3, 0x81, 0x04];
    request.extend(vec![0xff; MAX_REQUESTED_ASSETS / 8 + 1]);
    assert_eq!(
        postcard::from_bytes::<PreGameToServer>(&request),
        Err(postcard::Error::SerdeDeCustom)
    );
}

/// The caps are a contract between both ends (ADR 0012, D9): changing one is a protocol bump.
#[test]
fn the_snapshot_caps_are_pinned() {
    assert_eq!(MAX_SNAPSHOT_COMPRESSED_LEN, 4 << 20);
    assert_eq!(MAX_SNAPSHOT_LEN, 4 << 20);
}

/// Largest snapshot: variant (1) + `decompressed_len` varint (5) + payload length varint of
/// 4 MiB (4) + the payload.
#[test]
fn the_largest_snapshot_round_trips_at_its_size() {
    let msg = PreGameToClient::Snapshot(RegistrySnapshot {
        decompressed_len: u32::MAX,
        payload: payload(vec![0xab; MAX_SNAPSHOT_COMPRESSED_LEN]),
    });
    let bytes = encode(&msg);
    assert_eq!(bytes.len(), 1 + 5 + 4 + MAX_SNAPSHOT_COMPRESSED_LEN);
    assert_eq!(
        postcard::from_bytes::<PreGameToClient>(&bytes).unwrap(),
        msg
    );
}

#[test]
fn an_oversized_payload_cannot_be_built() {
    assert_eq!(
        SnapshotPayload::try_from(vec![0; MAX_SNAPSHOT_COMPRESSED_LEN + 1]),
        Err(SnapshotTooLarge {
            len: MAX_SNAPSHOT_COMPRESSED_LEN + 1
        })
    );
}

/// Same layout as `PreGameToClient::Snapshot`, with an unbounded payload: what a hostile
/// server could put on the wire.
#[derive(Serialize)]
#[expect(
    dead_code,
    reason = "`Refused` and `Manifest` only hold the indices of the variants after them"
)]
enum RawToClient {
    Announce {
        content_hash: [u8; 32],
        packs: Vec<String>,
    },
    Snapshot {
        decompressed_len: u32,
        payload: Vec<u8>,
    },
    Refused,
    Manifest(Vec<u8>),
    AssetPart {
        file: u16,
        offset: u32,
        bytes: Vec<u8>,
    },
}

#[test]
fn the_forged_layout_matches_the_real_one() {
    let real = PreGameToClient::Snapshot(RegistrySnapshot {
        decompressed_len: 7,
        payload: payload(vec![1, 2, 3]),
    });
    let forged = RawToClient::Snapshot {
        decompressed_len: 7,
        payload: vec![1, 2, 3],
    };
    assert_eq!(encode(&forged), encode(&real));
}

#[test]
fn a_payload_over_the_bound_is_rejected() {
    let bytes = encode(&RawToClient::Snapshot {
        decompressed_len: 1,
        payload: vec![0x5a; MAX_SNAPSHOT_COMPRESSED_LEN + 1],
    });
    // The bound rejects it (a custom serde error), not some unrelated layout error.
    assert_eq!(
        postcard::from_bytes::<PreGameToClient>(&bytes),
        Err(postcard::Error::SerdeDeCustom)
    );
}

/// The most and the longest a server may name go through; one more, or one byte more, does not.
#[test]
fn the_packs_announced_are_bounded_at_decode() {
    let announce = |ids: Vec<String>| {
        let mut bytes = encode(&RawToClient::Announce {
            content_hash: [1; 32],
            packs: ids,
        });
        bytes.push(0);
        bytes
    };
    let most = vec!["p".repeat(MAX_PACK_ID_BYTES); MAX_WORLD_PACKS];
    let bytes = announce(most.clone());
    // Variant, hash, count (two bytes), each id after its length, then no list of files.
    assert_eq!(
        bytes.len(),
        1 + 32 + 2 + MAX_WORLD_PACKS * (1 + MAX_PACK_ID_BYTES) + 1
    );
    assert_eq!(
        postcard::from_bytes::<PreGameToClient>(&bytes).unwrap(),
        PreGameToClient::Announce {
            content_hash: WireContentHash([1; 32]),
            packs: packs(&most),
            assets: None,
        }
    );
    let too_many = vec![String::new(); MAX_WORLD_PACKS + 1];
    let too_long = vec!["p".repeat(MAX_PACK_ID_BYTES + 1)];
    for ids in [too_many, too_long] {
        assert_eq!(
            postcard::from_bytes::<PreGameToClient>(&announce(ids)),
            Err(postcard::Error::SerdeDeCustom)
        );
    }
}

#[test]
fn a_huge_declared_length_is_rejected_without_allocating() {
    // Snapshot, decompressed_len 0, payload length near u64::MAX, then 3 bytes.
    let mut bytes = vec![1, 0];
    bytes.extend([0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01]);
    bytes.extend([1, 2, 3]);
    assert!(postcard::from_bytes::<PreGameToClient>(&bytes).is_err());
}

#[test]
fn truncated_messages_are_errors_not_panics() {
    let snapshot = encode(&PreGameToClient::Snapshot(RegistrySnapshot {
        decompressed_len: 300,
        payload: payload(vec![9; 40]),
    }));
    for cut in 0..snapshot.len() {
        assert!(postcard::from_bytes::<PreGameToClient>(&snapshot[..cut]).is_err());
    }
    let ready = encode(&PreGameToServer::Ready {
        content_hash: WireContentHash([3; 32]),
    });
    for cut in 0..ready.len() {
        assert!(postcard::from_bytes::<PreGameToServer>(&ready[..cut]).is_err());
    }
}

#[test]
fn unknown_variants_are_rejected() {
    assert!(postcard::from_bytes::<PreGameToClient>(&[5]).is_err());
    // `Refused` with reason 9 (8 is `PlayerLoadTimeout`, protocol v15).
    assert!(postcard::from_bytes::<PreGameToClient>(&[2, 9]).is_err());
    assert!(postcard::from_bytes::<PreGameToServer>(&[4]).is_err());
}

/// Golden bytes: if this snapshot changes, the wire format changed. Bump PROTOCOL_VERSION,
/// add a PROTOCOL_CHANGELOG.md entry, and have a human review the snapshot.
#[test]
fn golden_wire_format() {
    let counting: [u8; 32] = std::array::from_fn(|i| i as u8);
    let to_client = [
        (
            "announce",
            PreGameToClient::Announce {
                content_hash: WireContentHash(counting),
                packs: packs(&["mossholm".to_owned(), "ns".to_owned()]),
                assets: None,
            },
        ),
        (
            "announce with files",
            PreGameToClient::Announce {
                content_hash: WireContentHash([1; 32]),
                packs: packs(&[]),
                assets: Some(WireContentHash(counting)),
            },
        ),
        (
            "manifest",
            PreGameToClient::Manifest(bounded(vec![0x28, 0xb5, 0x2f, 0xfd])),
        ),
        (
            "asset part",
            PreGameToClient::AssetPart {
                file: 300,
                offset: 16_384,
                bytes: bounded(vec![1, 2, 3]),
            },
        ),
        (
            "snapshot",
            PreGameToClient::Snapshot(RegistrySnapshot {
                decompressed_len: 300,
                payload: payload(vec![0x28, 0xb5, 0x2f, 0xfd]),
            }),
        ),
        (
            "refused timeout",
            PreGameToClient::Refused(RefusalReason::Timeout),
        ),
        (
            "refused violation",
            PreGameToClient::Refused(RefusalReason::Violation),
        ),
        (
            "refused stopping",
            PreGameToClient::Refused(RefusalReason::Stopping),
        ),
        (
            "refused hash mismatch",
            PreGameToClient::Refused(RefusalReason::HashMismatch),
        ),
        (
            "refused already playing",
            PreGameToClient::Refused(RefusalReason::AlreadyPlaying),
        ),
        (
            "refused not saving",
            PreGameToClient::Refused(RefusalReason::NotSaving),
        ),
        (
            "refused player unavailable",
            PreGameToClient::Refused(RefusalReason::PlayerUnavailable),
        ),
        (
            "refused player load timeout",
            PreGameToClient::Refused(RefusalReason::PlayerLoadTimeout),
        ),
    ];
    let to_server = [
        ("request snapshot", PreGameToServer::RequestSnapshot),
        (
            "ready",
            PreGameToServer::Ready {
                content_hash: WireContentHash(counting),
            },
        ),
        ("request manifest", PreGameToServer::RequestManifest),
        (
            "request assets",
            PreGameToServer::RequestAssets(AssetSet::of([0, 9, 300])),
        ),
    ];
    let mut lines: Vec<String> = to_client
        .iter()
        .map(|(name, msg)| format!("to client, {name}: {}", hex(msg)))
        .collect();
    lines.extend(
        to_server
            .iter()
            .map(|(name, msg)| format!("to server, {name}: {}", hex(msg))),
    );
    insta::assert_snapshot!(lines.join("\n"));
}
