//! Wire format tests for client intents (`ClientIntent::EditRequest`, `ClientIntent::ChunkAck`,
//! `ClientIntent::SetViewDistance`, client -> server), block edits
//! (`WorldToClient::BlockChanged` / `WorldToClient::EditAck`, server -> client) and the view
//! distance answer (`WorldToClient::ViewDistance`). Round-trip, golden bytes, maximum size,
//! rejection.

#[path = "support/wire.rs"]
mod wire;

use game_protocol::{
    ClientIntent, CreatureId, Edit, EditResult, EmoteName, MAX_EMOTE_NAME_BYTES, PlaceAim,
    VIEW_DISTANCE_MAX, VIEW_DISTANCE_MIN, WorldToClient,
};
use game_voxel::{BlockId, BlockPos, ChunkRevision, Face, ItemTypeId};
use proptest::prelude::*;
use wire::{encode, hex};

/// Largest `EditRequest` (the largest `ClientIntent` but `Command`, whose bound is checked in
/// `tests/command_messages.rs`): variant (1) + seq (5) + tick (5) + edit variant (1) +
/// 3 × i32 varint (15) + face (1) + u16 varint (3) + the aim (protocol v14): hit (3 raw
/// bytes), yaw u16 varint (3), pitch i16 zigzag varint (3) and sneak (1).
/// `ChunkAck` = variant (1) + u16 varint (3) and an `Edit::BreakPart` (1 + 5 + 1 +
/// 15 + face 1 + hit 3) are smaller.
const MAX_INTENT_SIZE: usize = 1 + 5 + 5 + 1 + 15 + 1 + 3 + 3 + 3 + 3 + 1;
const MAX_CHUNK_ACK_SIZE: usize = 1 + 3;
/// `SetViewDistance` and `WorldToClient::ViewDistance`: variant (1) + one raw byte (postcard
/// writes a `u8` as is, never as a varint).
const VIEW_DISTANCE_SIZE: usize = 1 + 1;
/// Largest edit `WorldToClient`: `EditAck` = variant (1) + seq (5) + result variant (1) +
/// pos (15) + block (3) + second part (3) + fluid (3, ADR 0047); `CellChanged` = 1 + 15 + 3 + 3 + 5
/// and
/// `BlockChanged` = 1 + 15 + 3 + 5 are smaller.
const MAX_EDIT_WORLD_SIZE: usize = 1 + 5 + 1 + 15 + 3 + 3 + 3;

fn block_pos() -> impl Strategy<Value = BlockPos> {
    (any::<i32>(), any::<i32>(), any::<i32>()).prop_map(|(x, y, z)| BlockPos::new(x, y, z))
}

fn face() -> impl Strategy<Value = Face> {
    prop_oneof![
        Just(Face::NegX),
        Just(Face::PosX),
        Just(Face::NegY),
        Just(Face::PosY),
        Just(Face::NegZ),
        Just(Face::PosZ),
    ]
}

/// Any aim (protocol v14): every value is valid.
fn place_aim() -> impl Strategy<Value = PlaceAim> {
    (any::<[u8; 3]>(), any::<u16>(), any::<i16>(), any::<bool>()).prop_map(
        |(hit, yaw, pitch, sneak)| PlaceAim {
            hit,
            yaw,
            pitch,
            sneak,
        },
    )
}

fn edit() -> impl Strategy<Value = Edit> {
    prop_oneof![
        block_pos().prop_map(|block| Edit::Break { block }),
        (block_pos(), face(), any::<u16>(), place_aim()).prop_map(|(against, face, b, aim)| {
            Edit::Place {
                against,
                face,
                block: BlockId(b),
                aim,
            }
        }),
        (block_pos(), face(), any::<[u8; 3]>()).prop_map(|(block, face, hit)| Edit::BreakPart {
            block,
            face,
            hit
        }),
        (block_pos(), face(), any::<[u8; 3]>(), any::<u16>()).prop_map(
            |(block, face, hit, expected)| Edit::Interact {
                block,
                face,
                hit,
                expected: BlockId(expected),
            }
        ),
        (block_pos(), any::<u16>()).prop_map(|(cell, expected)| Edit::Scoop {
            cell,
            expected: BlockId(expected),
        }),
        (block_pos(), face(), any::<u16>()).prop_map(|(against, face, fluid)| Edit::Pour {
            against,
            face,
            fluid: BlockId(fluid),
        }),
    ]
}

fn world_edit_message() -> impl Strategy<Value = WorldToClient> {
    let result = prop_oneof![
        Just(EditResult::Accepted),
        (block_pos(), any::<u16>(), any::<u16>(), any::<u16>()).prop_map(|(pos, b, s, f)| {
            EditResult::Rejected {
                pos,
                actual: BlockId(b),
                actual_second: BlockId(s),
                actual_fluid: BlockId(f),
            }
        }),
    ];
    prop_oneof![
        (block_pos(), any::<u16>(), any::<u32>()).prop_map(|(pos, b, rev)| {
            WorldToClient::BlockChanged {
                pos,
                block: BlockId(b),
                revision: ChunkRevision(rev),
            }
        }),
        (any::<u32>(), result).prop_map(|(seq, result)| WorldToClient::EditAck { seq, result }),
        (block_pos(), any::<u16>(), any::<u16>(), any::<u32>()).prop_map(
            |(pos, first, second, rev)| WorldToClient::CellChanged {
                pos,
                first: BlockId(first),
                second: BlockId(second),
                revision: ChunkRevision(rev),
            }
        ),
    ]
}

proptest! {
    #[test]
    fn intent_roundtrip(seq in any::<u32>(), tick in any::<u32>(), edit in edit()) {
        let msg = ClientIntent::EditRequest { seq, tick, edit };
        let bytes = encode(&msg);
        prop_assert!(bytes.len() <= MAX_INTENT_SIZE);
        prop_assert_eq!(postcard::from_bytes::<ClientIntent>(&bytes).unwrap(), msg);
    }

    #[test]
    fn mine_roundtrip(tick in any::<u32>(), block in block_pos(), item in any::<Option<u16>>()) {
        let msg = ClientIntent::Mine { tick, block, item: item.map(ItemTypeId) };
        let bytes = encode(&msg);
        prop_assert!(bytes.len() <= MAX_INTENT_SIZE);
        prop_assert_eq!(postcard::from_bytes::<ClientIntent>(&bytes).unwrap(), msg);
    }

    #[test]
    fn hold_roundtrip(item in proptest::option::of(any::<u16>())) {
        let msg = ClientIntent::Hold { item: item.map(ItemTypeId) };
        let bytes = encode(&msg);
        prop_assert!(bytes.len() <= MAX_INTENT_SIZE);
        prop_assert_eq!(postcard::from_bytes::<ClientIntent>(&bytes).unwrap(), msg);
    }

    #[test]
    fn emote_roundtrip(
        tick in any::<u32>(),
        name in proptest::option::of("[a-z0-9_]{1,31}:[a-z0-9_]{1,32}"),
    ) {
        let emote = name.map(|name| EmoteName::new(&name).unwrap());
        let msg = ClientIntent::Emote { tick, emote };
        let bytes = encode(&msg);
        prop_assert!(bytes.len() <= 8 + MAX_EMOTE_NAME_BYTES);
        prop_assert_eq!(postcard::from_bytes::<ClientIntent>(&bytes).unwrap(), msg);
    }

    #[test]
    fn consume_roundtrip(tick in any::<u32>(), item in proptest::option::of(any::<u16>())) {
        let msg = ClientIntent::Consume { tick, item: item.map(ItemTypeId) };
        let bytes = encode(&msg);
        prop_assert!(bytes.len() <= MAX_INTENT_SIZE);
        prop_assert_eq!(postcard::from_bytes::<ClientIntent>(&bytes).unwrap(), msg);
    }

    #[test]
    fn use_item_roundtrip(
        tick in any::<u32>(),
        item in any::<u16>(),
        at in proptest::option::of(any::<(i32, i32, i32)>()),
    ) {
        let at = at.map(|(x, y, z)| BlockPos::new(x, y, z));
        let msg = ClientIntent::UseItem { tick, item: ItemTypeId(item), at };
        let bytes = encode(&msg);
        prop_assert!(bytes.len() <= MAX_INTENT_SIZE);
        prop_assert_eq!(postcard::from_bytes::<ClientIntent>(&bytes).unwrap(), msg);
    }

    #[test]
    fn use_on_roundtrip(
        tick in any::<u32>(),
        item in proptest::option::of(any::<u16>()),
        creature in any::<u32>(),
    ) {
        let (item, creature) = (item.map(ItemTypeId), CreatureId(creature));
        let msg = ClientIntent::UseOn { tick, item, creature };
        let bytes = encode(&msg);
        prop_assert!(bytes.len() <= MAX_INTENT_SIZE);
        prop_assert_eq!(postcard::from_bytes::<ClientIntent>(&bytes).unwrap(), msg);
    }

    #[test]
    fn strike_roundtrip(tick in any::<u32>(), players_behind in any::<u8>(), creatures_behind in any::<u8>()) {
        let msg = ClientIntent::Strike { tick, players_behind, creatures_behind };
        let bytes = encode(&msg);
        prop_assert!(bytes.len() <= MAX_INTENT_SIZE);
        prop_assert_eq!(postcard::from_bytes::<ClientIntent>(&bytes).unwrap(), msg);
        // Cut short, it is refused.
        prop_assert!(postcard::from_bytes::<ClientIntent>(&bytes[..bytes.len() - 1]).is_err());
    }

    #[test]
    fn let_go_roundtrip(tick in any::<u32>()) {
        let msg = ClientIntent::LetGo { tick };
        let bytes = encode(&msg);
        prop_assert!(bytes.len() <= MAX_INTENT_SIZE);
        prop_assert_eq!(postcard::from_bytes::<ClientIntent>(&bytes).unwrap(), msg);
        prop_assert!(postcard::from_bytes::<ClientIntent>(&bytes[..bytes.len() - 1]).is_err());
    }

    #[test]
    fn realm_entered_roundtrip(epoch in any::<u32>()) {
        let msg = ClientIntent::RealmEntered { epoch };
        let bytes = encode(&msg);
        prop_assert!(bytes.len() <= MAX_INTENT_SIZE);
        prop_assert_eq!(postcard::from_bytes::<ClientIntent>(&bytes).unwrap(), msg);
        prop_assert!(postcard::from_bytes::<ClientIntent>(&bytes[..bytes.len() - 1]).is_err());
    }

    #[test]
    fn stop_mining_roundtrip(tick in any::<u32>()) {
        let msg = ClientIntent::StopMining { tick };
        let bytes = encode(&msg);
        prop_assert!(bytes.len() <= MAX_INTENT_SIZE);
        prop_assert_eq!(postcard::from_bytes::<ClientIntent>(&bytes).unwrap(), msg);
    }

    #[test]
    fn chunk_ack_roundtrip(count in any::<u16>()) {
        let msg = ClientIntent::ChunkAck { count };
        let bytes = encode(&msg);
        prop_assert!(bytes.len() <= MAX_CHUNK_ACK_SIZE);
        prop_assert_eq!(postcard::from_bytes::<ClientIntent>(&bytes).unwrap(), msg);
    }

    /// Every byte is a valid request on the wire: the server clamps it, decoding does not.
    #[test]
    fn view_distance_roundtrip(chunks in any::<u8>()) {
        let request = ClientIntent::SetViewDistance { chunks };
        let bytes = encode(&request);
        prop_assert_eq!(bytes.len(), VIEW_DISTANCE_SIZE);
        prop_assert_eq!(postcard::from_bytes::<ClientIntent>(&bytes).unwrap(), request);
        let answer = WorldToClient::ViewDistance { chunks };
        let bytes = encode(&answer);
        prop_assert_eq!(bytes.len(), VIEW_DISTANCE_SIZE);
        prop_assert_eq!(postcard::from_bytes::<WorldToClient>(&bytes).unwrap(), answer);
    }

    #[test]
    fn world_edit_roundtrip(msg in world_edit_message()) {
        let bytes = encode(&msg);
        prop_assert!(bytes.len() <= MAX_EDIT_WORLD_SIZE);
        prop_assert_eq!(postcard::from_bytes::<WorldToClient>(&bytes).unwrap(), msg);
    }

    /// Any input decodes to a value or an error, never a panic.
    #[test]
    fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..40)) {
        let _ = postcard::from_bytes::<ClientIntent>(&bytes);
        let _ = postcard::from_bytes::<WorldToClient>(&bytes);
    }
}

const MIN: BlockPos = BlockPos::new(i32::MIN, i32::MIN, i32::MIN);

#[test]
fn largest_messages_hit_the_max_size() {
    let intent = ClientIntent::EditRequest {
        seq: u32::MAX,
        tick: u32::MAX,
        edit: Edit::Place {
            against: MIN,
            face: Face::PosZ,
            block: BlockId(u16::MAX),
            aim: PlaceAim {
                hit: [255; 3],
                yaw: u16::MAX,
                pitch: i16::MIN,
                sneak: true,
            },
        },
    };
    assert_eq!(encode(&intent).len(), MAX_INTENT_SIZE);
    let ack = ClientIntent::ChunkAck { count: u16::MAX };
    assert_eq!(encode(&ack).len(), MAX_CHUNK_ACK_SIZE);
    const { assert!(MAX_CHUNK_ACK_SIZE <= MAX_INTENT_SIZE) };
    let view = ClientIntent::SetViewDistance { chunks: u8::MAX };
    assert_eq!(encode(&view).len(), VIEW_DISTANCE_SIZE);
    const { assert!(VIEW_DISTANCE_SIZE <= MAX_INTENT_SIZE) };
    let ack = WorldToClient::EditAck {
        seq: u32::MAX,
        result: EditResult::Rejected {
            pos: MIN,
            actual: BlockId(u16::MAX),
            actual_second: BlockId(u16::MAX),
            actual_fluid: BlockId(u16::MAX),
        },
    };
    assert_eq!(encode(&ack).len(), MAX_EDIT_WORLD_SIZE);
    // Well under the 1200-byte fragmentation threshold: one packet each.
    const { assert!(MAX_INTENT_SIZE < 1200 && MAX_EDIT_WORLD_SIZE < 1200) };
}

#[test]
fn invalid_bytes_are_rejected() {
    // ClientIntent variant 24 does not exist (yet; 23 is `RealmEntered`, the last).
    assert!(postcard::from_bytes::<ClientIntent>(&[14, 0, 0]).is_ok());
    assert!(postcard::from_bytes::<ClientIntent>(&[15]).is_ok());
    assert!(postcard::from_bytes::<ClientIntent>(&[16, 0, 0]).is_ok());
    assert!(postcard::from_bytes::<ClientIntent>(&[17, 0, 0, 0]).is_ok());
    assert!(postcard::from_bytes::<ClientIntent>(&[20, 0, 0, 0]).is_ok());
    assert!(postcard::from_bytes::<ClientIntent>(&[21, 0, 0, 0]).is_ok());
    assert!(postcard::from_bytes::<ClientIntent>(&[22, 0]).is_ok());
    assert!(postcard::from_bytes::<ClientIntent>(&[23, 0]).is_ok());
    assert!(postcard::from_bytes::<ClientIntent>(&[24, 0, 0, 0, 0]).is_err());
    // An item that is neither, and a creature cut off.
    assert!(postcard::from_bytes::<ClientIntent>(&[20, 0, 2, 0]).is_err());
    assert!(postcard::from_bytes::<ClientIntent>(&[20, 0, 1, 0]).is_err());
    // A block that is neither, and one cut short.
    assert!(postcard::from_bytes::<ClientIntent>(&[17, 0, 0, 2]).is_err());
    assert!(postcard::from_bytes::<ClientIntent>(&[17, 0, 0, 1, 0, 0]).is_err());
    // An option that is neither, and an item cut short.
    assert!(postcard::from_bytes::<ClientIntent>(&[16, 0, 2]).is_err());
    assert!(postcard::from_bytes::<ClientIntent>(&[16, 0, 1]).is_err());
    // An emote's name: no pack, a character no name has, too long, longer than what follows.
    let emote = |name: &[u8]| {
        let length = u8::try_from(name.len()).unwrap();
        postcard::from_bytes::<ClientIntent>(&[&[14, 0, 1, length], name].concat())
    };
    assert!(emote(b"a:b").is_ok());
    let longest = [b"a:", [b'b'; MAX_EMOTE_NAME_BYTES - 2].as_slice()].concat();
    assert!(emote(&longest).is_ok());
    let longer = [longest.as_slice(), b"b"].concat();
    for name in [&b""[..], b"b", b"a:", b"a:B", b"a:b:c", b"a:\xFF", &longer] {
        assert!(emote(name).is_err(), "{name:?}");
    }
    assert!(postcard::from_bytes::<ClientIntent>(&[14, 1, 200, b'a', b':', b'b']).is_err());
    // SetViewDistance without its byte.
    assert!(postcard::from_bytes::<ClientIntent>(&[2]).is_err());
    // WorldToClient::ViewDistance without its byte.
    assert!(postcard::from_bytes::<WorldToClient>(&[4]).is_err());
    // ChunkAck, count = a 3-byte varint over u16::MAX (65 536).
    assert!(postcard::from_bytes::<ClientIntent>(&[1, 0x80, 0x80, 0x04]).is_err());
    // ChunkAck without its count.
    assert!(postcard::from_bytes::<ClientIntent>(&[1]).is_err());
    // EditRequest, seq 0, tick 0, Edit variant 6 does not exist (5 is `Pour`, ADR 0047).
    assert!(postcard::from_bytes::<ClientIntent>(&[0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0]).is_err());
    // EditRequest, seq 0, tick 0, Scoop at (0, 0, 0), no expected state; Pour on a face there is not.
    assert!(postcard::from_bytes::<ClientIntent>(&[0, 0, 0, 4, 0, 0, 0]).is_err());
    assert!(postcard::from_bytes::<ClientIntent>(&[0, 0, 0, 5, 0, 0, 0, 6, 1]).is_err());
    // EditRequest, seq 0, tick 0, Interact at (0, 0, 0), face 0, a hit, no expected state.
    assert!(postcard::from_bytes::<ClientIntent>(&[0, 0, 0, 3, 0, 0, 0, 0, 1, 2, 3]).is_err());
    // EditRequest, seq 0, tick 0, BreakPart at (0, 0, 0), face 0, a hit of two bytes only.
    assert!(postcard::from_bytes::<ClientIntent>(&[0, 0, 0, 2, 0, 0, 0, 0, 1, 2]).is_err());
    // EditRequest, seq 0, tick 0, Place at (0, 0, 0), face 6 does not exist.
    assert!(postcard::from_bytes::<ClientIntent>(&[0, 0, 0, 1, 0, 0, 0, 6, 1]).is_err());
    // EditRequest, seq 0, tick 0, Break, x = a 6-byte varint (overflows i32).
    let overlong = [0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01, 0, 0];
    assert!(postcard::from_bytes::<ClientIntent>(&overlong).is_err());
    // EditAck, seq 0, EditResult variant 2 does not exist.
    assert!(postcard::from_bytes::<WorldToClient>(&[3, 0, 2, 0, 0, 0, 0]).is_err());
}

#[test]
fn truncated_messages_are_errors_not_panics() {
    let intent = encode(&ClientIntent::EditRequest {
        seq: 70_000,
        tick: 70_000,
        edit: Edit::Place {
            against: BlockPos::new(-5, 300, 1 << 20),
            face: Face::NegZ,
            block: BlockId(1000),
            aim: PlaceAim::default(),
        },
    });
    for cut in 0..intent.len() {
        assert!(postcard::from_bytes::<ClientIntent>(&intent[..cut]).is_err());
    }
    let ack = encode(&WorldToClient::EditAck {
        seq: 70_000,
        result: EditResult::Rejected {
            pos: BlockPos::new(-5, 300, 1 << 20),
            actual: BlockId(1000),
            actual_second: BlockId::AIR,
            actual_fluid: BlockId::AIR,
        },
    });
    for cut in 0..ack.len() {
        assert!(postcard::from_bytes::<WorldToClient>(&ack[..cut]).is_err());
    }
}

#[test]
fn view_distance_bounds_are_a_valid_range() {
    const { assert!(2 <= VIEW_DISTANCE_MIN && VIEW_DISTANCE_MIN < VIEW_DISTANCE_MAX) };
    // The bounds and anything between encode the same way: one variant byte, one raw byte.
    for chunks in [VIEW_DISTANCE_MIN, VIEW_DISTANCE_MAX] {
        assert_eq!(
            encode(&ClientIntent::SetViewDistance { chunks }),
            [2, chunks]
        );
    }
}

/// The target is the aimed cell, for a break as for a placement (ADR 0035: where a placement
/// lands is `game_sim::edit_cells`'s, decided from the world, not from the message).
#[test]
fn edit_target() {
    let against = BlockPos::new(1, 2, 3);
    let place = Edit::Place {
        against,
        face: Face::NegY,
        block: BlockId(4),
        aim: PlaceAim::default(),
    };
    assert_eq!(place.targeted(), against);
    assert_eq!(Edit::Break { block: against }.targeted(), against);
}

/// The aim of a click on a full block's face centre: the face's side at its own extreme
/// (0, or 255 for the far side), the two other axes at the middle.
#[test]
fn an_aim_at_a_face_centre_lies_on_that_face() {
    for (face, hit) in [
        (Face::NegX, [0, 128, 128]),
        (Face::PosX, [255, 128, 128]),
        (Face::NegY, [128, 0, 128]),
        (Face::PosY, [128, 255, 128]),
        (Face::NegZ, [128, 128, 0]),
        (Face::PosZ, [128, 128, 255]),
    ] {
        let aim = PlaceAim::at_face_centre(face);
        assert_eq!((aim.hit, aim.yaw, aim.pitch), (hit, 0, 0), "{face:?}");
    }
}

/// Golden bytes: if this snapshot changes, the wire format changed. Bump PROTOCOL_VERSION,
/// add a PROTOCOL_CHANGELOG.md entry, and have a human review the snapshot.
#[test]
fn golden_wire_format() {
    let intents = [
        (
            "break at origin, seq 0, tick 0",
            ClientIntent::EditRequest {
                seq: 0,
                tick: 0,
                edit: Edit::Break {
                    block: BlockPos::new(0, 0, 0),
                },
            },
        ),
        (
            "place block 300 on +Y of (-1, 64, 1023), seq 300, tick 70000, unaimed",
            ClientIntent::EditRequest {
                seq: 300,
                tick: 70_000,
                edit: Edit::Place {
                    against: BlockPos::new(-1, 64, 1023),
                    face: Face::PosY,
                    block: BlockId(300),
                    aim: PlaceAim::default(),
                },
            },
        ),
        (
            "place block 5 on -X of (2, 3, 4), seq 7, tick 1, hit (0, 128, 255), yaw 16384, pitch -8192, sneaking",
            ClientIntent::EditRequest {
                seq: 7,
                tick: 1,
                edit: Edit::Place {
                    against: BlockPos::new(2, 3, 4),
                    face: Face::NegX,
                    block: BlockId(5),
                    aim: PlaceAim {
                        hit: [0, 128, 255],
                        yaw: 16_384,
                        pitch: -8192,
                        sneak: true,
                    },
                },
            },
        ),
        (
            "break the part of (1, -2, 3) hit on +X at (255, 64, 128), seq 9, tick 2",
            ClientIntent::EditRequest {
                seq: 9,
                tick: 2,
                edit: Edit::BreakPart {
                    block: BlockPos::new(1, -2, 3),
                    face: Face::PosX,
                    hit: [255, 64, 128],
                },
            },
        ),
        (
            "interact with (1, -2, 3) hit on +X at (144, 128, 128), expecting block 7, seq 10, tick 3",
            ClientIntent::EditRequest {
                seq: 10,
                tick: 3,
                edit: Edit::Interact {
                    block: BlockPos::new(1, -2, 3),
                    face: Face::PosX,
                    hit: [144, 128, 128],
                    expected: BlockId(7),
                },
            },
        ),
        (
            "take the source 7 of (1, -2, 3), seq 11, tick 4",
            ClientIntent::EditRequest {
                seq: 11,
                tick: 4,
                edit: Edit::Scoop {
                    cell: BlockPos::new(1, -2, 3),
                    expected: BlockId(7),
                },
            },
        ),
        (
            "pour the source 300 on +X of (1, -2, 3), seq 12, tick 5",
            ClientIntent::EditRequest {
                seq: 12,
                tick: 5,
                edit: Edit::Pour {
                    against: BlockPos::new(1, -2, 3),
                    face: Face::PosX,
                    fluid: BlockId(300),
                },
            },
        ),
        ("chunk ack of 1", ClientIntent::ChunkAck { count: 1 }),
        ("chunk ack of 300", ClientIntent::ChunkAck { count: 300 }),
        (
            "view distance 12",
            ClientIntent::SetViewDistance { chunks: 12 },
        ),
        (
            "view distance 255 (out of range, clamped by the server)",
            ClientIntent::SetViewDistance { chunks: 255 },
        ),
        (
            "mine (-2, 5, 7) from tick 300 with item 4",
            ClientIntent::Mine {
                tick: 300,
                block: BlockPos::new(-2, 5, 7),
                item: Some(ItemTypeId(4)),
            },
        ),
        (
            "mine (0, -1, 0) from tick 1 by hand",
            ClientIntent::Mine {
                tick: 1,
                block: BlockPos::new(0, -1, 0),
                item: None,
            },
        ),
        (
            "stop mining from tick 300",
            ClientIntent::StopMining { tick: 300 },
        ),
        (
            "hold item 300",
            ClientIntent::Hold {
                item: Some(ItemTypeId(300)),
            },
        ),
        ("hold nothing", ClientIntent::Hold { item: None }),
        (
            "play an emote",
            ClientIntent::Emote {
                tick: 1000,
                emote: EmoteName::new("my_mod:bow"),
            },
        ),
        (
            "play no emote",
            ClientIntent::Emote {
                tick: 1000,
                emote: None,
            },
        ),
        ("come back", ClientIntent::ComeBack),
        (
            "consume item 300",
            ClientIntent::Consume {
                tick: 1000,
                item: Some(ItemTypeId(300)),
            },
        ),
        (
            "consume no more",
            ClientIntent::Consume {
                tick: 1000,
                item: None,
            },
        ),
        (
            "use item 300 on (-2, 5, 7)",
            ClientIntent::UseItem {
                tick: 1000,
                item: ItemTypeId(300),
                at: Some(BlockPos::new(-2, 5, 7)),
            },
        ),
        (
            "use item 300 on nothing",
            ClientIntent::UseItem {
                tick: 1000,
                item: ItemTypeId(300),
                at: None,
            },
        ),
        (
            "use item 300 on the creature 5",
            ClientIntent::UseOn {
                tick: 1000,
                item: Some(ItemTypeId(300)),
                creature: CreatureId(5),
            },
        ),
        (
            "use an empty hand on the creature 300",
            ClientIntent::UseOn {
                tick: 1000,
                item: None,
                creature: CreatureId(300),
            },
        ),
        (
            "strike, players 6 ticks behind and creatures 200",
            ClientIntent::Strike {
                tick: 1000,
                players_behind: 6,
                creatures_behind: 200,
            },
        ),
        ("let go", ClientIntent::LetGo { tick: 1000 }),
        (
            "the land of the epoch 300 entered",
            ClientIntent::RealmEntered { epoch: 300 },
        ),
    ];
    let world = [
        (
            "block (-2, 5, 7) changed to 3, revision 1",
            WorldToClient::BlockChanged {
                pos: BlockPos::new(-2, 5, 7),
                block: BlockId(3),
                revision: ChunkRevision(1),
            },
        ),
        (
            "ack seq 300 accepted",
            WorldToClient::EditAck {
                seq: 300,
                result: EditResult::Accepted,
            },
        ),
        (
            "ack seq 1 rejected, (0, -1, 0) is block 2 with block 3 as its second part and fluid 4",
            WorldToClient::EditAck {
                seq: 1,
                result: EditResult::Rejected {
                    pos: BlockPos::new(0, -1, 0),
                    actual: BlockId(2),
                    actual_second: BlockId(3),
                    actual_fluid: BlockId(4),
                },
            },
        ),
        (
            "view distance is 8",
            WorldToClient::ViewDistance { chunks: 8 },
        ),
        (
            "cell (4, 0, -4) holds blocks 6 and 7, revision 2",
            WorldToClient::CellChanged {
                pos: BlockPos::new(4, 0, -4),
                first: BlockId(6),
                second: BlockId(7),
                revision: ChunkRevision(2),
            },
        ),
    ];
    let mut dump = String::new();
    for (name, msg) in intents {
        dump += &format!("ClientIntent {name}: {}\n", hex(&msg));
    }
    for (name, msg) in world {
        dump += &format!("WorldToClient {name}: {}\n", hex(&msg));
    }
    insta::assert_snapshot!(dump);
}
