//! Wire format tests for `WorldToClient`: round-trip, golden bytes, maximum size, rejection.

#[path = "support/wire.rs"]
mod wire;

use game_protocol::{
    BIOME_COLUMNS, BiomeRun, BlockPush, BoundedList, BoundedText, ChangedCell, ChunkBiomes,
    ChunkPayload, ContentName, DayTime, DeathLine, DeathPart, EffectName, EmoteName, EncodedChunk,
    EnterRealm, FallenColumn, FlightEnd, FlightEvent, FlightId, Flying, GaugeNow, GaugesNow,
    ItemBroke, LyingEnd, LyingEvent, LyingId, LyingStack, MAX_CHANGED_CELLS, MAX_CHUNK_PAYLOAD_LEN,
    MAX_CONTENT_NAME_BYTES, MAX_DEATH_LINES, MAX_FALLEN_COLUMNS, MAX_FLIGHT_EVENTS,
    MAX_LYING_EVENTS, MAX_PUSHED_CELLS, MAX_TOLD_GAUGES, ParticlesStarted, PayloadTooLarge, Points,
    SkyMask, SoundName, SoundStarted, StartsAt, WeatherNow, WeatherSpell, WorldToClient,
};
use game_voxel::{
    BlockId, BlockPos, ChunkPos, ChunkRevision, ChunkStorage, Face, ItemTypeId, SubBlockPos,
};
use proptest::prelude::*;
use serde::Serialize;
use std::num::NonZeroU16;
use wire::{encode, hex};

/// Largest encoded message: variant (1) + 3 × i32 varint (5 each) + u32 varint (5) +
/// payload variant (1) + length varint of 65 825 (3) + 65 825 bytes, then the second layer: option
/// tag (1) and a payload as large, then the sky (ADR 0042): its
/// variant (1) and 32 × u32 varint (5 each), then the fluid layer (ADR 0047), as the second, then the
/// biomes (ADR 0019): their variant (1), the runs' count (2) and 1,024 runs of a column (2 each).
const MAX_ENCODED_SIZE: usize = 1
    + 15
    + 5
    + (1 + 3 + MAX_CHUNK_PAYLOAD_LEN)
    + (1 + 1 + 3 + MAX_CHUNK_PAYLOAD_LEN)
    + (1 + 32 * 5)
    + (1 + 1 + 3 + MAX_CHUNK_PAYLOAD_LEN)
    + (1 + 2 + BIOME_COLUMNS * 2);

#[expect(
    clippy::unwrap_used,
    reason = "test helper outside #[test]: the length is checked by the caller"
)]
fn encoded(bytes: Vec<u8>) -> ChunkPayload {
    ChunkPayload::Encoded(EncodedChunk::try_from(bytes).unwrap())
}

fn enter_realm() -> impl Strategy<Value = EnterRealm> {
    (
        (any::<u32>(), proptest::option::of("[a-z]{1,8}:[a-z_]{1,8}")),
        (proptest::option::of(any::<u16>()), any::<bool>()),
        (proptest::option::of(any::<u16>()), chunk_pos()),
    )
        .prop_map(
            |((epoch, realm), (sky, own_day), (edge, arrival))| EnterRealm {
                epoch,
                realm: realm.and_then(|name| ContentName::new(&name)),
                sky,
                own_day,
                edge,
                arrival,
            },
        )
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

/// Any map: a few biomes, cut anywhere, or one a column.
fn biomes() -> impl Strategy<Value = ChunkBiomes> {
    let cuts = proptest::collection::vec((any::<u8>(), 0..BIOME_COLUMNS), 0..12);
    prop_oneof![
        any::<u8>().prop_map(ChunkBiomes::Uniform),
        cuts.prop_map(|cuts| {
            let mut columns = [0; BIOME_COLUMNS];
            for (biome, from) in cuts {
                columns[from..].fill(biome);
            }
            ChunkBiomes::of(&columns)
        }),
        proptest::collection::vec(any::<u8>(), BIOME_COLUMNS).prop_map(|biomes| {
            let mut columns = [0; BIOME_COLUMNS];
            columns.copy_from_slice(&biomes);
            ChunkBiomes::of(&columns)
        }),
    ]
}

/// A map whose neighbouring columns all differ: the largest there is.
fn checkered() -> ChunkBiomes {
    ChunkBiomes::of(&std::array::from_fn(|at| (at % 2) as u8))
}

fn day_time() -> impl Strategy<Value = DayTime> {
    let times = (any::<u32>(), any::<u64>(), any::<u32>(), any::<u32>());
    (times, any::<u32>(), any::<bool>()).prop_map(|((tick, clock, day, ticks), rate, running)| {
        DayTime {
            tick,
            clock,
            day,
            ticks,
            rate,
            running,
        }
    })
}

fn weather() -> impl Strategy<Value = WeatherNow> {
    let spell =
        || (any::<u8>(), any::<u64>()).prop_map(|(weather, from)| WeatherSpell { weather, from });
    let maybe = proptest::option::of;
    (maybe(spell()), spell(), maybe(spell())).prop_map(|(previous, present, next)| WeatherNow {
        previous,
        present,
        next,
    })
}

fn particles() -> impl Strategy<Value = ParticlesStarted> {
    let point = any::<[i32; 3]>();
    ("[a-z_]{1,31}:[a-z_/]{1,31}", any::<bool>(), point).prop_filter_map(
        "no name",
        |(name, block, [x, y, z])| {
            let at = if block {
                StartsAt::Block(BlockPos::new(x, y, z))
            } else {
                StartsAt::Point(SubBlockPos { x, y, z })
            };
            let effect = EffectName::new(&name)?;
            Some(ParticlesStarted { effect, at })
        },
    )
}

fn sound() -> impl Strategy<Value = SoundStarted> {
    particles().prop_map(|ParticlesStarted { effect, at }| SoundStarted { sound: effect, at })
}

#[expect(
    clippy::unwrap_used,
    reason = "test helper outside #[test]: the length is within the strategy's bound"
)]
fn gauges() -> impl Strategy<Value = GaugesNow> {
    let one = (any::<u8>(), any::<[i32; 3]>()).prop_map(|(gauge, [value, rate, max])| GaugeNow {
        gauge,
        max,
        value,
        rate,
    });
    (
        any::<u32>(),
        proptest::collection::vec(one, 0..=MAX_TOLD_GAUGES),
    )
        .prop_map(|(tick, gauges)| GaugesNow {
            tick,
            gauges: BoundedList::new(gauges).unwrap(),
        })
}

fn lying() -> impl Strategy<Value = LyingEvent> {
    let point = || any::<[i32; 3]>().prop_map(|[x, y, z]| SubBlockPos { x, y, z });
    let of = (any::<u32>(), any::<u16>(), any::<NonZeroU16>());
    (0..7_usize, of, point(), point()).prop_map(|(event, (id, kind, count), at, vel)| {
        let id = LyingId(id);
        let stack = LyingStack {
            id,
            kind: ItemTypeId(kind),
            count,
            at,
            vel,
            points: (count.get() % 2 == 0).then_some(Points {
                yaw: kind,
                pitch: i8::MIN,
            }),
            improved: kind % 2 == 0,
        };
        let ends = [
            LyingEnd::Away,
            LyingEnd::Late,
            LyingEnd::Joined,
            LyingEnd::Destroyed,
        ];
        match event {
            0 => LyingEvent::Here(stack),
            1 => LyingEvent::Came(stack),
            2 => LyingEvent::Moves { id, at, vel },
            3 => LyingEvent::Rests { id, at },
            4 => LyingEvent::Count { id, count },
            5 => LyingEvent::Taken {
                id,
                to: at,
                left: kind,
            },
            _ => LyingEvent::Gone {
                id,
                why: ends[usize::from(kind % 4)],
            },
        }
    })
}

#[expect(
    clippy::unwrap_used,
    reason = "test helper outside #[test]: the strategy gives names alone"
)]
fn death_line() -> impl Strategy<Value = DeathLine> {
    let name = || "[a-z]{1,8}:[a-z_]{1,20}".prop_map(|name| ContentName::new(&name).unwrap());
    let harm = (name(), any::<u32>()).prop_map(|(harm, taken)| DeathPart::Harm { harm, taken });
    let what = prop_oneof![harm, name().prop_map(|status| DeathPart::Ended { status })];
    (what, any::<u16>()).prop_map(|(what, ago_s)| DeathLine { what, ago_s })
}

fn flight() -> impl Strategy<Value = FlightEvent> {
    let point = || any::<[i32; 3]>().prop_map(|[x, y, z]| SubBlockPos { x, y, z });
    let of = (
        any::<u32>(),
        any::<u16>(),
        any::<Option<u16>>(),
        any::<u8>(),
    );
    (0..5_usize, of, point(), point()).prop_map(|(event, of, at, vel)| {
        let (id, projectile, item, bounced) = of;
        let id = FlightId(id);
        let flying = Flying {
            id,
            projectile,
            item: item.map(ItemTypeId),
            at,
            vel,
            bounced,
            improved: bounced % 2 == 0,
        };
        let ended = |how| FlightEvent::Ended { id, at, how };
        match event {
            0 => FlightEvent::Left(flying),
            1 => FlightEvent::Here(flying),
            2 => ended(FlightEnd::Block),
            3 => ended(FlightEnd::Body),
            _ => ended(FlightEnd::Late),
        }
    })
}

#[expect(
    clippy::expect_used,
    reason = "test helper outside #[test]: each strategy makes only what fits"
)]
fn message() -> impl Strategy<Value = WorldToClient> {
    let payload = prop_oneof![
        any::<u16>().prop_map(|b| ChunkPayload::Uniform(BlockId(b))),
        proptest::collection::vec(any::<u8>(), 0..512).prop_map(encoded),
    ];
    let layer = || {
        proptest::option::of(prop_oneof![
            any::<u16>().prop_map(|b| ChunkPayload::Uniform(BlockId(b))),
            proptest::collection::vec(any::<u8>(), 0..512).prop_map(encoded),
        ])
    };
    prop_oneof![
        (
            chunk_pos(),
            any::<u32>(),
            payload,
            layer(),
            sky(),
            layer(),
            biomes()
        )
            .prop_map(|(pos, rev, payload, parts, sky, fluids, biomes)| {
                WorldToClient::ChunkData {
                    pos,
                    revision: ChunkRevision(rev),
                    payload,
                    parts,
                    sky,
                    fluids,
                    biomes,
                }
            }),
        chunk_pos().prop_map(|pos| WorldToClient::ChunkUnload { pos }),
        (chunk_pos(), sky()).prop_map(|(pos, sky)| WorldToClient::SkyChanged { pos, sky }),
        (chunk_pos(), 0..6_usize, any::<u32>()).prop_map(|(at, face, seed)| {
            WorldToClient::StructureCollapsed {
                cut: BlockPos::new(at.x, at.y, at.z),
                toward: Face::ALL[face],
                seed,
            }
        }),
        (
            chunk_pos(),
            any::<u32>(),
            proptest::collection::vec((any::<u16>(), any::<u16>()), 0..=MAX_CHANGED_CELLS)
        )
            .prop_map(|(chunk, rev, cells)| WorldToClient::BlocksChanged {
                chunk,
                revision: ChunkRevision(rev),
                cells: changed(&cells),
            }),
        (
            chunk_pos(),
            any::<u32>(),
            proptest::collection::vec((any::<u16>(), any::<u16>()), 0..=MAX_CHANGED_CELLS)
        )
            .prop_map(|(chunk, rev, cells)| WorldToClient::FluidsChanged {
                chunk,
                revision: ChunkRevision(rev),
                cells: changed(&cells),
            }),
        Just(WorldToClient::SavesStopped),
        day_time().prop_map(WorldToClient::DayTime),
        weather().prop_map(WorldToClient::Weather),
        particles().prop_map(WorldToClient::Particles),
        sound().prop_map(WorldToClient::Sound),
        (".{0,64}", any::<u8>()).prop_map(|(text, seconds)| WorldToClient::Notice {
            text: BoundedText::new(&text).expect("64 characters are at most 256 bytes"),
            seconds,
        }),
        proptest::collection::vec("[a-z]{1,8}:[a-z]{1,8}", 0..=8).prop_map(|names| {
            let names = names
                .iter()
                .map(|name| EmoteName::new(name).expect("a name"));
            WorldToClient::EmotesOffered {
                emotes: BoundedList::new(names.collect()).expect("8 are at most 64"),
            }
        }),
        gauges().prop_map(WorldToClient::Gauges),
        proptest::collection::vec(lying(), 0..=MAX_LYING_EVENTS).prop_map(|events| {
            WorldToClient::Lying {
                events: BoundedList::new(events).expect("at most the bound"),
            }
        }),
        any::<(u16, i32, i32, i32)>().prop_map(|(item, x, y, z)| {
            WorldToClient::ItemBroke(ItemBroke {
                item: ItemTypeId(item),
                at: SubBlockPos::new(x, y, z),
            })
        }),
        any::<bool>().prop_map(WorldToClient::PlayersHarmPlayers),
        enter_realm().prop_map(WorldToClient::EnterRealm),
        Just(WorldToClient::StaysInRealm),
        proptest::collection::vec(flight(), 0..=MAX_FLIGHT_EVENTS).prop_map(|events| {
            WorldToClient::Flights {
                events: BoundedList::new(events).expect("at most the bound"),
            }
        }),
        (
            proptest::option::of("[a-z0-9_.]{0,160}"),
            proptest::collection::vec(death_line(), 0..=MAX_DEATH_LINES)
        )
            .prop_map(|(words, lines)| WorldToClient::Died {
                words: words.map(|words| BoundedText::new(&words).expect("160 bytes at most")),
                lines: BoundedList::new(lines).expect("at most the bound"),
            }),
        proptest::collection::vec(
            (chunk_pos(), any::<u16>(), any::<u16>()),
            0..=MAX_FALLEN_COLUMNS
        )
        .prop_map(|columns| WorldToClient::ColumnsFell {
            columns: fallen(&columns),
        }),
        (
            chunk_pos(),
            proptest::sample::select(Face::ALL.to_vec()),
            any::<u16>(),
            any::<u16>(),
            proptest::collection::vec(any::<[i8; 3]>(), 0..=MAX_PUSHED_CELLS)
        )
            .prop_map(|(mover, toward, ticks, out, cells)| pushed(
                mover, toward, ticks, out, cells
            )),
    ]
}

/// A `BlocksPushed` of `cells` (at most `MAX_PUSHED_CELLS`).
#[expect(
    clippy::unwrap_used,
    reason = "test helper outside #[test]: callers stay within the bound"
)]
fn pushed(
    mover: ChunkPos,
    toward: Face,
    ticks: u16,
    out: u16,
    cells: Vec<[i8; 3]>,
) -> WorldToClient {
    WorldToClient::BlocksPushed {
        push: BlockPush {
            mover: BlockPos::new(mover.x, mover.y, mover.z),
            toward,
            ticks,
            out: BlockId(out),
            cells: BoundedList::new(cells).unwrap(),
        },
    }
}

/// A `ColumnsFell`'s columns from `(bottom, height, distance)` (at most `MAX_FALLEN_COLUMNS`).
#[expect(
    clippy::unwrap_used,
    reason = "test helper outside #[test]: callers stay within the bound"
)]
fn fallen(columns: &[(ChunkPos, u16, u16)]) -> BoundedList<FallenColumn, MAX_FALLEN_COLUMNS> {
    BoundedList::new(
        columns
            .iter()
            .map(|&(at, height, distance)| FallenColumn {
                bottom: BlockPos::new(at.x, at.y, at.z),
                height,
                distance,
            })
            .collect(),
    )
    .unwrap()
}

/// A `BlocksChanged`'s cells from `(index, block)` pairs (at most `MAX_CHANGED_CELLS`).
#[expect(
    clippy::unwrap_used,
    reason = "test helper outside #[test]: callers stay within the bound"
)]
fn changed(cells: &[(u16, u16)]) -> BoundedList<ChangedCell, MAX_CHANGED_CELLS> {
    BoundedList::new(
        cells
            .iter()
            .map(|&(index, block)| ChangedCell {
                index,
                block: BlockId(block),
            })
            .collect(),
    )
    .unwrap()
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

fn max_chunk_data(
    payload: ChunkPayload,
    parts: Option<ChunkPayload>,
    fluids: Option<ChunkPayload>,
    biomes: ChunkBiomes,
) -> WorldToClient {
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
        fluids,
        biomes,
    }
}

#[test]
fn largest_message_round_trips_at_max_size() {
    let msg = max_chunk_data(
        encoded(vec![0xab; MAX_CHUNK_PAYLOAD_LEN]),
        Some(encoded(vec![0xcd; MAX_CHUNK_PAYLOAD_LEN])),
        Some(encoded(vec![0xef; MAX_CHUNK_PAYLOAD_LEN])),
        checkered(),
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
        fluids: Option<RawPayload>,
        biomes: ChunkBiomes,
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
        fluids: None,
        biomes: ChunkBiomes::default(),
    })
}

/// A chunk whose second layer is `len` bytes long, the blocks one byte.
fn raw_chunk_data_with_parts(len: usize) -> Vec<u8> {
    encode(&RawWorldToClient::ChunkData {
        pos: ChunkPos { x: -1, y: 2, z: -3 },
        revision: ChunkRevision(9),
        payload: RawPayload::Encoded(vec![1]),
        parts: Some(RawPayload::Encoded(vec![0x5a; len])),
        sky: SkyMask::Open,
        fluids: None,
        biomes: ChunkBiomes::default(),
    })
}

/// A chunk whose fluid layer (ADR 0047) is `len` bytes long, the blocks one byte.
fn raw_chunk_data_with_fluids(len: usize) -> Vec<u8> {
    encode(&RawWorldToClient::ChunkData {
        pos: ChunkPos { x: -1, y: 2, z: -3 },
        revision: ChunkRevision(9),
        payload: RawPayload::Encoded(vec![1]),
        parts: None,
        sky: SkyMask::Open,
        fluids: Some(RawPayload::Encoded(vec![0x5a; len])),
        biomes: ChunkBiomes::default(),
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
        fluids: None,
        biomes: ChunkBiomes::default(),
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

/// And W5 for the fluids: each layer is bounded like the blocks.
#[test]
fn a_layer_over_the_bound_is_rejected() {
    for forge in [raw_chunk_data_with_parts, raw_chunk_data_with_fluids] {
        let at_bound = forge(MAX_CHUNK_PAYLOAD_LEN);
        assert!(postcard::from_bytes::<WorldToClient>(&at_bound).is_ok());
        assert_eq!(
            postcard::from_bytes::<WorldToClient>(&forge(MAX_CHUNK_PAYLOAD_LEN + 1)),
            Err(postcard::Error::SerdeDeCustom)
        );
    }
}

/// The runs `(biome, columns)` as a peer may send them, whatever they hold.
fn forged_runs(runs: &[(u8, u16)]) -> Result<ChunkBiomes, postcard::Error> {
    let runs = runs.iter();
    let runs: Vec<_> = runs
        .map(|&(biome, columns)| BiomeRun { biome, columns })
        .collect();
    let mut bytes = vec![1];
    bytes.extend(encode(&runs));
    postcard::from_bytes(&bytes)
}

/// Runs name each column once: what is read of them never goes past a chunk, nor stops before.
#[test]
fn biomes_that_are_not_a_whole_chunk_are_rejected() {
    let map = forged_runs(&[(3, 1000), (0, 24)]).unwrap();
    let columns = map.columns();
    assert_eq!(columns.len(), BIOME_COLUMNS);
    assert_eq!((columns[999], columns[1000]), (3, 0));
    for runs in [
        &[][..],
        &[(1, 1023)],
        &[(1, 1025)],
        &[(1, 1024), (2, 0)],
        &[(1, u16::MAX), (2, u16::MAX)],
    ] {
        assert!(forged_runs(runs).is_err(), "{runs:?}");
    }
    let many = [(1, 1); BIOME_COLUMNS + 1];
    assert!(forged_runs(&many).is_err());
    assert!(forged_runs(&many[1..]).is_ok());
    // More runs declared than there may be, then nothing.
    let huge = [1, 0xff, 0xff, 0xff, 0xff, 0x0f, 1, 1];
    assert!(postcard::from_bytes::<ChunkBiomes>(&huge).is_err());
}

#[test]
fn a_map_of_one_biome_takes_two_bytes() {
    assert_eq!(encode(&ChunkBiomes::of(&[7; BIOME_COLUMNS])), [0, 7]);
    assert_eq!(ChunkBiomes::Uniform(7).columns(), [7; BIOME_COLUMNS]);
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
        Some(encoded(vec![3; 5])),
        ChunkBiomes::of(&std::array::from_fn(|at| u8::from(at > 700))),
    ));
    for cut in 0..bytes.len() {
        assert!(postcard::from_bytes::<WorldToClient>(&bytes[..cut]).is_err());
    }
}

#[test]
fn unknown_variants_are_rejected() {
    // WorldToClient variant 29 does not exist (2, 3, 4 and 7, `CellChanged`:
    // `tests/edit_messages.rs`; 5 is `CommandReply`, protocol v12, and 6 `CommandNames`,
    // v13: `tests/command_messages.rs`; 8 `SkyChanged`, ADR 0042; 9
    // `StructureCollapsed` and 10 `BlocksChanged`, ADR 0045; 11 `FluidsChanged`, ADR 0047;
    // 12 `SavesStopped`, protocol v15; 13 `ColumnsFell`, ADR 0045; 14 `BlocksPushed`, ADR 0057;
    // 15 `DayTime`, ADR 0080; 16 `Weather`, ADR 0081;
    // 17 `Particles`, ADR 0083; 18 `Sound`, ADR 0084; 19 `Notice`,
    // ADR 0050; 20 `EmotesOffered`, ADR 0050; 21 `Gauges` and 22 `Died`, ADR 0086; 23 `Lying`,
    // ADR 0091; 24 `ItemBroke`, protocol v60; 25 `PlayersHarmPlayers`, ADR 0101; 26 `Flights`,
    // ADR 0106; 27 `EnterRealm` and 28 `StaysInRealm`, ADR 0109).
    assert!(postcard::from_bytes::<WorldToClient>(&[29, 0, 0, 0, 0, 0, 0, 0]).is_err());
    assert!(postcard::from_bytes::<WorldToClient>(&[27, 1, 0, 0, 0, 0, 0, 0, 0]).is_ok());
    // A realm whose name is none, one cut short.
    assert!(postcard::from_bytes::<WorldToClient>(&[27, 1, 1, 1, 97, 0, 0, 0, 0, 0, 0]).is_err());
    assert!(postcard::from_bytes::<WorldToClient>(&[27, 1, 0, 0, 0, 0, 0, 0]).is_err());
    // Players who neither may harm one another nor may not.
    assert!(postcard::from_bytes::<WorldToClient>(&[25, 1]).is_ok());
    assert!(postcard::from_bytes::<WorldToClient>(&[25, 2]).is_err());
    // A stack of one item that lies there, one of none, one neither improved nor not, an event of variant 7, an end of
    // variant 4.
    let lies = |count, improved| [23, 1, 0, 1, 0, count, 0, 0, 0, 0, 0, 0, 0, improved];
    assert!(postcard::from_bytes::<WorldToClient>(&lies(1, 1)).is_ok());
    assert!(postcard::from_bytes::<WorldToClient>(&lies(0, 1)).is_err());
    assert!(postcard::from_bytes::<WorldToClient>(&lies(1, 2)).is_err());
    assert!(postcard::from_bytes::<WorldToClient>(&[23, 1, 7, 1, 0]).is_err());
    assert!(postcard::from_bytes::<WorldToClient>(&[23, 1, 6, 1, 3]).is_ok());
    assert!(postcard::from_bytes::<WorldToClient>(&[23, 1, 6, 1, 4]).is_err());
    // A death of six lines, one of a third part, one by a harm that is no name.
    assert!(postcard::from_bytes::<WorldToClient>(&[22, 0, 1, 1, 3, 97, 58, 98, 0]).is_ok());
    assert!(postcard::from_bytes::<WorldToClient>(&[22, 0, 1, 2, 3, 97, 58, 98, 0]).is_err());
    assert!(postcard::from_bytes::<WorldToClient>(&[22, 0, 1, 1, 3, 97, 98, 98, 0]).is_err());
    let six: Vec<u8> = [22, 0, 6]
        .into_iter()
        .chain([1, 3, 97, 58, 98, 0].repeat(6))
        .collect();
    assert!(postcard::from_bytes::<WorldToClient>(&six).is_err());
    // A push of nothing, then one to face 6 (there are six).
    assert!(postcard::from_bytes::<WorldToClient>(&[14, 0, 0, 0, 5, 0, 0, 0]).is_ok());
    assert!(postcard::from_bytes::<WorldToClient>(&[14, 0, 0, 0, 6, 0, 0, 0]).is_err());
    // A day whose clock neither runs nor stands still.
    assert!(postcard::from_bytes::<WorldToClient>(&[15, 0, 0, 0, 0, 0, 1]).is_ok());
    assert!(postcard::from_bytes::<WorldToClient>(&[15, 0, 0, 0, 0, 0, 2]).is_err());
    // A weather whose next one is neither there nor missing.
    assert!(postcard::from_bytes::<WorldToClient>(&[16, 0, 1, 5, 0]).is_ok());
    assert!(postcard::from_bytes::<WorldToClient>(&[16, 0, 1, 5, 2]).is_err());
    // An effect `a:b`, one whose name has no pack, and one at a place of no kind.
    assert!(postcard::from_bytes::<WorldToClient>(&[17, 3, 97, 58, 98, 0, 0, 0, 0]).is_ok());
    assert!(postcard::from_bytes::<WorldToClient>(&[17, 3, 97, 98, 98, 0, 0, 0, 0]).is_err());
    assert!(postcard::from_bytes::<WorldToClient>(&[17, 3, 97, 58, 98, 2, 0, 0, 0]).is_err());
    let long = format!("a:{}", "b".repeat(63));
    assert!(EffectName::new(&long).is_none());
    // A collapse toward face 6 (there are six).
    assert!(postcard::from_bytes::<WorldToClient>(&[9, 0, 0, 0, 6, 0]).is_err());
    // A sky mask of variant 3 does not exist (after a uniform chunk without a second layer).
    assert!(postcard::from_bytes::<WorldToClient>(&[0, 0, 0, 0, 0, 0, 0, 0, 3]).is_err());
    // ChunkData whose second layer has option tag 2 (neither `None` nor `Some`).
    assert!(postcard::from_bytes::<WorldToClient>(&[0, 0, 0, 0, 0, 0, 0, 2]).is_err());
    // ChunkData whose fluid layer has option tag 2, and one without its fluid layer.
    assert!(postcard::from_bytes::<WorldToClient>(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 2]).is_err());
    assert!(postcard::from_bytes::<WorldToClient>(&[0, 0, 0, 0, 0, 0, 0, 0, 0]).is_err());
    // A chunk without its biomes, and one whose biomes are of variant 2.
    assert!(postcard::from_bytes::<WorldToClient>(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0]).is_err());
    let mut chunk = [0; 12];
    assert!(postcard::from_bytes::<WorldToClient>(&chunk).is_ok());
    chunk[10] = 2;
    assert!(postcard::from_bytes::<WorldToClient>(&chunk).is_err());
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
                fluids: None,
                biomes: ChunkBiomes::default(),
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
                fluids: None,
                biomes: ChunkBiomes::default(),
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
                fluids: None,
                biomes: ChunkBiomes::default(),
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
                fluids: None,
                biomes: ChunkBiomes::default(),
            },
        ),
        (
            "uniform air, its first 1000 columns of biome 2, the others of none",
            WorldToClient::ChunkData {
                pos: ChunkPos::default(),
                revision: ChunkRevision(0),
                payload: ChunkPayload::Uniform(BlockId::AIR),
                parts: None,
                sky: SkyMask::Open,
                fluids: None,
                biomes: ChunkBiomes::of(&std::array::from_fn(|at| if at < 1000 { 2 } else { 0 })),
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
        (
            "structure cut at (5, 64, -7) falling east, seed 77",
            WorldToClient::StructureCollapsed {
                cut: BlockPos::new(5, 64, -7),
                toward: Face::PosX,
                seed: 77,
            },
        ),
        (
            "blocks changed in (0, 2, -1) up to revision 12: cells 0 and 32767 to air, 1056 to 300",
            WorldToClient::BlocksChanged {
                chunk: ChunkPos { x: 0, y: 2, z: -1 },
                revision: ChunkRevision(12),
                cells: changed(&[(0, 0), (32_767, 0), (1_056, 300)]),
            },
        ),
        (
            "uniform air filled with fluid 301",
            WorldToClient::ChunkData {
                pos: ChunkPos { x: 1, y: 0, z: 0 },
                revision: ChunkRevision(2),
                payload: ChunkPayload::Uniform(BlockId::AIR),
                parts: None,
                sky: SkyMask::Open,
                fluids: Some(ChunkPayload::Uniform(BlockId(301))),
                biomes: ChunkBiomes::default(),
            },
        ),
        (
            "fluids changed in (0, 1, -1) up to revision 7: cell 5 to 301, 1029 to none",
            WorldToClient::FluidsChanged {
                chunk: ChunkPos { x: 0, y: 1, z: -1 },
                revision: ChunkRevision(7),
                cells: changed(&[(5, 301), (1_029, 0)]),
            },
        ),
        (
            "the world can no longer be saved",
            WorldToClient::SavesStopped,
        ),
        (
            "columns fell: 3 blocks from (5, 70, -7) down 12, 1 from (-1, 0, 2) down 200",
            WorldToClient::ColumnsFell {
                columns: fallen(&[
                    (ChunkPos { x: 5, y: 70, z: -7 }, 3, 12),
                    (ChunkPos { x: -1, y: 0, z: 2 }, 1, 200),
                ]),
            },
        ),
        (
            "pushed east in 3 ticks from (5, 70, -7): 300 out of the mover, the cells 1 east of \
             it and 1 west 2 under",
            pushed(
                ChunkPos { x: 5, y: 70, z: -7 },
                Face::PosX,
                3,
                300,
                vec![[0, 0, 0], [1, 0, 0], [-1, -2, 0]],
            ),
        ),
        (
            "tick 1000, clock 5000: 37800 ticks into day 3, at the usual rate, running",
            WorldToClient::DayTime(DayTime {
                tick: 1_000,
                clock: 5_000,
                day: 3,
                ticks: 37_800,
                rate: 65_536,
                running: true,
            }),
        ),
        (
            "weather 0 until clock 5000, 2 since, 1 from 20000",
            WorldToClient::Weather(WeatherNow {
                previous: Some(WeatherSpell {
                    weather: 0,
                    from: 0,
                }),
                present: WeatherSpell {
                    weather: 2,
                    from: 5_000,
                },
                next: Some(WeatherSpell {
                    weather: 1,
                    from: 20_000,
                }),
            }),
        ),
        (
            "weather 3 since clock 90, no end known",
            WorldToClient::Weather(WeatherNow {
                previous: None,
                present: WeatherSpell {
                    weather: 3,
                    from: 90,
                },
                next: None,
            }),
        ),
        (
            "particles a:b in the block 1 2 -3",
            WorldToClient::Particles(ParticlesStarted {
                effect: EffectName::new("a:b").unwrap(),
                at: StartsAt::Block(BlockPos::new(1, 2, -3)),
            }),
        ),
        (
            "particles a:b at 1.5 2 0",
            WorldToClient::Particles(ParticlesStarted {
                effect: EffectName::new("a:b").unwrap(),
                at: StartsAt::Point(SubBlockPos {
                    x: 6144,
                    y: 8192,
                    z: 0,
                }),
            }),
        ),
        (
            "the sound a:b in the block 1 2 -3",
            WorldToClient::Sound(SoundStarted {
                sound: SoundName::new("a:b").unwrap(),
                at: StartsAt::Block(BlockPos::new(1, 2, -3)),
            }),
        ),
        (
            "the sound a:b at 1.5 2 0",
            WorldToClient::Sound(SoundStarted {
                sound: SoundName::new("a:b").unwrap(),
                at: StartsAt::Point(SubBlockPos {
                    x: 6144,
                    y: 8192,
                    z: 0,
                }),
            }),
        ),
        (
            "the notice hi for 8 seconds",
            WorldToClient::Notice {
                text: BoundedText::new("hi").unwrap(),
                seconds: 8,
            },
        ),
        (
            "one emote offered",
            WorldToClient::EmotesOffered {
                emotes: BoundedList::new(vec![EmoteName::new("ns:wave").unwrap()]).unwrap(),
            },
        ),
        (
            "gauges at tick 90, one at 20 of 24 and one at 7.5 of 15 that falls by 1 a second",
            WorldToClient::Gauges(GaugesNow {
                tick: 90,
                gauges: BoundedList::new(vec![
                    GaugeNow {
                        gauge: 0,
                        value: 20_000,
                        rate: 0,
                        max: 24_000,
                    },
                    GaugeNow {
                        gauge: 1,
                        value: 7_500,
                        rate: -1_000,
                        max: 15_000,
                    },
                ])
                .unwrap(),
            }),
        ),
        (
            "died, in the words of a.b, of 5.5 by a:c just now, a:d over for 3 s",
            WorldToClient::Died {
                words: Some(BoundedText::new("a.b").unwrap()),
                lines: BoundedList::new(vec![
                    DeathLine {
                        what: DeathPart::Harm {
                            harm: ContentName::new("a:c").unwrap(),
                            taken: 5_500,
                        },
                        ago_s: 0,
                    },
                    DeathLine {
                        what: DeathPart::Ended {
                            status: ContentName::new("a:d").unwrap(),
                        },
                        ago_s: 3,
                    },
                ])
                .unwrap(),
            },
        ),
        (
            "died, in no words",
            WorldToClient::Died {
                words: None,
                lines: BoundedList::default(),
            },
        ),
        (
            "12 of the item 3 lie at 1.5 2 0, named 7",
            WorldToClient::Lying {
                events: BoundedList::new(vec![LyingEvent::Here(LyingStack {
                    id: LyingId(7),
                    kind: ItemTypeId(3),
                    count: NonZeroU16::new(12).unwrap(),
                    at: SubBlockPos::new(6144, 8192, 0),
                    vel: SubBlockPos::default(),
                    points: Some(Points {
                        yaw: 300,
                        pitch: -5,
                    }),
                    improved: true,
                })])
                .unwrap(),
            },
        ),
        (
            "8 comes, 7 moves, 8 rests, 7 is 5, is taken but 2, 8 is destroyed",
            WorldToClient::Lying {
                events: BoundedList::new(vec![
                    LyingEvent::Came(LyingStack {
                        id: LyingId(8),
                        kind: ItemTypeId(300),
                        count: NonZeroU16::MIN,
                        at: SubBlockPos::new(0, -4096, 4096),
                        vel: SubBlockPos::new(0, 273, -819),
                        points: None,
                        improved: false,
                    }),
                    LyingEvent::Moves {
                        id: LyingId(7),
                        at: SubBlockPos::new(6144, 8192, 0),
                        vel: SubBlockPos::new(0, -126, 0),
                    },
                    LyingEvent::Rests {
                        id: LyingId(8),
                        at: SubBlockPos::default(),
                    },
                    LyingEvent::Count {
                        id: LyingId(7),
                        count: NonZeroU16::new(5).unwrap(),
                    },
                    LyingEvent::Taken {
                        id: LyingId(7),
                        to: SubBlockPos::new(0, 4096, 0),
                        left: 2,
                    },
                    LyingEvent::Gone {
                        id: LyingId(8),
                        why: LyingEnd::Destroyed,
                    },
                ])
                .unwrap(),
            },
        ),
        (
            "the item 3 breaks at 1.5 2 0",
            WorldToClient::ItemBroke(ItemBroke {
                item: ItemTypeId(3),
                at: SubBlockPos::new(6144, 8192, 0),
            }),
        ),
        (
            "players may harm one another",
            WorldToClient::PlayersHarmPlayers(true),
        ),
        (
            "the projectile 2 leaves as the item 300, another is there, a third ended",
            WorldToClient::Flights {
                events: BoundedList::new(vec![
                    FlightEvent::Left(Flying {
                        id: FlightId(300),
                        projectile: 2,
                        item: Some(ItemTypeId(300)),
                        at: SubBlockPos::new(6144, 8192, 0),
                        vel: SubBlockPos::new(0, 273, -819),
                        bounced: 0,
                        improved: true,
                    }),
                    FlightEvent::Here(Flying {
                        id: FlightId(7),
                        projectile: 300,
                        item: None,
                        at: SubBlockPos::default(),
                        vel: SubBlockPos::default(),
                        bounced: 3,
                        improved: false,
                    }),
                    FlightEvent::Ended {
                        id: FlightId(1),
                        at: SubBlockPos::new(1, 2, 3),
                        how: FlightEnd::Body,
                    },
                ])
                .unwrap(),
            },
        ),
        (
            "the main realm entered, the first time",
            WorldToClient::EnterRealm(EnterRealm {
                epoch: 1,
                realm: None,
                sky: None,
                own_day: false,
                edge: None,
                arrival: ChunkPos::new(0, 0, 0),
            }),
        ),
        (
            "a:b entered, under the sky 2, at an hour that stands still, 4 chunks each way, in (-1, 2, 3)",
            WorldToClient::EnterRealm(EnterRealm {
                epoch: 300,
                realm: ContentName::new("a:b"),
                sky: Some(2),
                own_day: true,
                edge: Some(4),
                arrival: ChunkPos::new(-1, 2, 3),
            }),
        ),
        ("the player stays in its realm", WorldToClient::StaysInRealm),
    ];
    let dump: String = cases
        .iter()
        .map(|(name, msg)| format!("{name}: {}\n", hex(msg)))
        .collect();
    insta::assert_snapshot!(dump);
}

/// ADR 0086: as many gauges as the packs may have, with the widest values, fit in one packet, and one
/// more is refused at decode.
#[test]
fn gauges_are_bounded_by_their_count() {
    let widest = GaugeNow {
        gauge: u8::MAX,
        value: i32::MIN,
        rate: i32::MIN,
        max: i32::MIN,
    };
    let told = |count| (u32::MAX, vec![widest; count]);
    let message = WorldToClient::Gauges(GaugesNow {
        tick: u32::MAX,
        gauges: BoundedList::new(told(MAX_TOLD_GAUGES).1).unwrap(),
    });
    assert!(encode(&message).len() <= 1_200);
    let read = |count| postcard::from_bytes::<GaugesNow>(&encode(&told(count)));
    assert!(read(MAX_TOLD_GAUGES).is_ok());
    assert!(read(MAX_TOLD_GAUGES + 1).is_err());
}

/// ADR 0109: the widest is far within one packet.
#[test]
fn a_realm_entered_is_one_packet() {
    let widest = WorldToClient::EnterRealm(EnterRealm {
        epoch: u32::MAX,
        realm: ContentName::new(&format!("a:{}", "b".repeat(MAX_CONTENT_NAME_BYTES - 2))),
        sky: Some(u16::MAX),
        own_day: true,
        edge: Some(u16::MAX),
        arrival: ChunkPos::new(i32::MIN, i32::MIN, i32::MIN),
    });
    assert!(encode(&widest).len() <= 100);
}

/// ADR 0091: as many events as a message may carry, each the widest, fit in one packet, and one more is
/// refused at decode.
#[test]
fn lying_stacks_are_bounded_by_their_events() {
    let far = SubBlockPos::new(i32::MIN, i32::MIN, i32::MIN);
    let widest = LyingEvent::Came(LyingStack {
        id: LyingId(u32::MAX),
        kind: ItemTypeId(u16::MAX),
        count: NonZeroU16::MAX,
        at: far,
        vel: far,
        points: Some(Points {
            yaw: u16::MAX,
            pitch: i8::MIN,
        }),
        improved: true,
    });
    let message = WorldToClient::Lying {
        events: BoundedList::new(vec![widest; MAX_LYING_EVENTS]).unwrap(),
    };
    assert!(encode(&message).len() <= 1_200);
    let read = |count| {
        let bytes = encode(&vec![widest; count]);
        postcard::from_bytes::<BoundedList<LyingEvent, MAX_LYING_EVENTS>>(&bytes)
    };
    assert!(read(MAX_LYING_EVENTS).is_ok());
    assert!(read(MAX_LYING_EVENTS + 1).is_err());
}

/// ADR 0106: as many events as a message may carry, each the widest, fit in one packet, and one more is refused at
/// decode.
#[test]
fn flights_are_bounded_by_their_events() {
    let far = SubBlockPos::new(i32::MIN, i32::MIN, i32::MIN);
    let widest = FlightEvent::Left(Flying {
        id: FlightId(u32::MAX),
        projectile: u16::MAX,
        item: Some(ItemTypeId(u16::MAX)),
        at: far,
        vel: far,
        bounced: u8::MAX,
        improved: true,
    });
    let message = WorldToClient::Flights {
        events: BoundedList::new(vec![widest; MAX_FLIGHT_EVENTS]).unwrap(),
    };
    assert!(encode(&message).len() <= 1_200);
    let read = |count| {
        let bytes = encode(&vec![widest; count]);
        postcard::from_bytes::<BoundedList<FlightEvent, MAX_FLIGHT_EVENTS>>(&bytes)
    };
    assert!(read(MAX_FLIGHT_EVENTS).is_ok());
    assert!(read(MAX_FLIGHT_EVENTS + 1).is_err());
}

/// ADR 0045: a `BlocksChanged` of `MAX_CHANGED_CELLS` cells with the widest values fits the
/// protocol's 1,200 bytes, and one cell more is refused at decode, before it is kept.
#[test]
fn blocks_changed_is_bounded_by_its_cells() {
    let widest = WorldToClient::BlocksChanged {
        chunk: ChunkPos {
            x: i32::MIN,
            y: i32::MIN,
            z: i32::MIN,
        },
        revision: ChunkRevision(u32::MAX),
        cells: changed(&[(u16::MAX, u16::MAX); MAX_CHANGED_CELLS]),
    };
    let bytes = encode(&widest);
    assert!(bytes.len() < 1_200, "{} bytes", bytes.len());
    assert_eq!(
        postcard::from_bytes::<WorldToClient>(&bytes).unwrap(),
        widest
    );
    #[derive(Serialize)]
    enum Forged {
        #[expect(dead_code, reason = "only here for the variant index")]
        Before([u8; 10]),
        BlocksChanged {
            chunk: ChunkPos,
            revision: ChunkRevision,
            cells: Vec<ChangedCell>,
        },
    }
    // Variant 1 of `Forged` encodes as 1: put `BlocksChanged`'s index (10) in front instead.
    let mut over = encode(&Forged::BlocksChanged {
        chunk: ChunkPos::default(),
        revision: ChunkRevision(200),
        cells: vec![
            ChangedCell {
                index: 1,
                block: BlockId::AIR,
            };
            MAX_CHANGED_CELLS + 1
        ],
    });
    assert_eq!(over.first(), Some(&1));
    if let Some(variant) = over.first_mut() {
        *variant = 10;
    }
    assert!(postcard::from_bytes::<WorldToClient>(&over).is_err());
    // The same bytes with one cell fewer decode: the count is what refused them.
    let mut at_bound = encode(&Forged::BlocksChanged {
        chunk: ChunkPos::default(),
        revision: ChunkRevision(200),
        cells: vec![
            ChangedCell {
                index: 1,
                block: BlockId::AIR,
            };
            MAX_CHANGED_CELLS
        ],
    });
    if let Some(variant) = at_bound.first_mut() {
        *variant = 10;
    }
    assert!(postcard::from_bytes::<WorldToClient>(&at_bound).is_ok());
    // `FluidsChanged` (ADR 0047), the next variant, has the same layout and bound.
    for (bytes, decodes) in [(&mut over, false), (&mut at_bound, true)] {
        if let Some(variant) = bytes.first_mut() {
            *variant = 11;
        }
        assert_eq!(
            postcard::from_bytes::<WorldToClient>(bytes).is_ok(),
            decodes
        );
    }
}

/// ADR 0045: a `ColumnsFell` of `MAX_FALLEN_COLUMNS` columns with the widest values fits the
/// protocol's 1,200 bytes, and one column more is refused at decode.
#[test]
fn columns_fell_is_bounded_by_its_columns() {
    let corner = ChunkPos {
        x: i32::MIN,
        y: i32::MIN,
        z: i32::MIN,
    };
    let widest = WorldToClient::ColumnsFell {
        columns: fallen(&[(corner, u16::MAX, u16::MAX); MAX_FALLEN_COLUMNS]),
    };
    let mut bytes = encode(&widest);
    assert!(bytes.len() < 1_200, "{} bytes", bytes.len());
    assert_eq!(
        postcard::from_bytes::<WorldToClient>(&bytes).unwrap(),
        widest
    );
    // One column more: the count, its byte after the variant's, then the column's bytes.
    let column = bytes[bytes.len() - 21..].to_vec();
    assert_eq!(bytes[1], 48);
    bytes[1] += 1;
    bytes.extend(column);
    assert!(postcard::from_bytes::<WorldToClient>(&bytes).is_err());
}

/// ADR 0057: a `BlocksPushed` of `MAX_PUSHED_CELLS` cells with the widest values fits the
/// protocol's 1,200 bytes, and one cell more is refused at decode.
#[test]
fn blocks_pushed_is_bounded_by_its_cells() {
    let corner = ChunkPos {
        x: i32::MIN,
        y: i32::MIN,
        z: i32::MIN,
    };
    let cells = vec![[i8::MIN; 3]; MAX_PUSHED_CELLS];
    let widest = pushed(corner, Face::PosZ, u16::MAX, u16::MAX, cells);
    let mut bytes = encode(&widest);
    assert!(bytes.len() < 1_200, "{} bytes", bytes.len());
    assert_eq!(
        postcard::from_bytes::<WorldToClient>(&bytes).unwrap(),
        widest
    );
    // One cell more: the count, its byte before the cells', then the cell's three.
    let count = bytes.len() - 3 * MAX_PUSHED_CELLS - 1;
    assert_eq!(usize::from(bytes[count]), MAX_PUSHED_CELLS);
    bytes[count] += 1;
    bytes.extend([0; 3]);
    assert!(postcard::from_bytes::<WorldToClient>(&bytes).is_err());
}

/// What a push names comes back as it was given, but for what it cannot name.
#[test]
fn a_push_names_the_cells_near_its_mover() {
    let mover = BlockPos::new(-40, 100, 7);
    let near = [mover, BlockPos::new(87, 100, 7), BlockPos::new(-168, 99, 8)];
    let far = [
        BlockPos::new(88, 100, 7),
        BlockPos::new(i32::MAX, 100, 7),
        BlockPos::new(-40, 100, i32::MIN),
    ];
    let push = BlockPush::new(
        mover,
        Face::NegX,
        3,
        BlockId(4),
        near.into_iter().chain(far),
    );
    let push = push.unwrap();
    assert!(push.left().eq(near));
    let many = std::iter::repeat_n(mover, MAX_PUSHED_CELLS + 9);
    let push = BlockPush::new(mover, Face::NegX, 3, BlockId(4), many).unwrap();
    assert_eq!(push.left().count(), MAX_PUSHED_CELLS);
    // Said by a hostile server: no cell out of the world, and no overflow.
    let edge = BlockPos::new(i32::MAX, i32::MIN, 0);
    let push = BlockPush {
        mover: edge,
        cells: BoundedList::new(vec![[127, -128, 0], [0, 0, 0]]).unwrap(),
        ..push
    };
    assert_eq!(push.left().count(), 0);
}

/// ADR 0042: one byte when every column or none is open, the columns otherwise, and
/// back to the same columns.
#[test]
fn a_sky_mask_is_one_byte_when_even() {
    use game_voxel::chunk::ColumnMask;
    assert_eq!(SkyMask::of(ColumnMask::FULL), SkyMask::Open);
    assert_eq!(SkyMask::of(ColumnMask::EMPTY), SkyMask::Closed);
    assert_eq!(encode(&SkyMask::Open).len(), 1);
    let mut some = ColumnMask::EMPTY;
    some.insert(31, 0);
    some.insert(0, 31);
    assert_eq!(SkyMask::of(some).columns(), some);
    assert_eq!(SkyMask::Open.columns(), ColumnMask::FULL);
}
