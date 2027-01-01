//! What the client makes of what it is told of flights: the way between their two ends, and a server that says anything.

use game_content::projectiles::{Flight, FlightTable};
use game_protocol::FlightEnd;
use game_voxel::{BlockPos, ChunkPos, ChunkStorage};

use super::*;

const U: i32 = SUB_BLOCK_UNITS;
const FRAME: f32 = 1.0 / 60.0;

fn items() -> ItemRegistry {
    let flight = Flight {
        gravity: 0,
        drag: 0,
        size: U / 10,
        lasts_ms: 1000,
        bounces: None,
        through: Vec::new(),
        shows: None,
    };
    let flights = FlightTable::new(vec![("mod:dart".to_owned(), flight)]).unwrap();
    ItemRegistry::default().with_flights(flights).unwrap()
}

/// A chunk with a wall at `x` = 20.
fn land() -> (VoxelWorld, BlockRegistry) {
    let blocks = game_content::test_support::shipped_registry();
    let stone = blocks.id_of("mossholm_survival:stone").unwrap();
    let mut world = VoxelWorld::default();
    world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    for z in 0..32 {
        for y in 0..32 {
            world.set_block(BlockPos::new(20, y, z), stone);
        }
    }
    (world, blocks)
}

/// At (4, 8, 8), half a block a tick towards +X.
fn dart(id: u32) -> Flying {
    Flying {
        id: FlightId(id),
        projectile: 0,
        item: Some(ItemTypeId(3)),
        at: SubBlockPos::new(4 * U, 8 * U, 8 * U),
        vel: SubBlockPos::new(U / 2, 0, 0),
        bounced: 0,
        improved: false,
    }
}

fn only(flights: &Flights) -> DrawnFlight {
    let mut drawn = flights.drawn();
    let (_, one) = drawn.next().unwrap();
    assert!(drawn.next().is_none());
    one
}

#[test]
fn one_that_leaves_goes_its_way_and_waits_at_the_wall_for_its_end() {
    let ((world, blocks), items) = (land(), items());
    let mut flights = Flights::default();
    flights.told(FlightEvent::Left(dart(1)), &items);
    assert_eq!(flights.left, [(ItemTypeId(3), Vec3::new(4.0, 8.0, 8.0))]);
    for _ in 0..60 {
        flights.advance(FRAME, (&world, &blocks), &items);
    }
    let half = only(&flights);
    // 30 ticks, one more or less by the moment of its own in a tick.
    assert!((half.at.x - 19.0).abs() < 1.1, "{half:?}");
    assert_eq!(half.ahead, Vec3::X);
    for _ in 0..30 {
        flights.advance(FRAME, (&world, &blocks), &items);
    }
    let waits = only(&flights);
    assert!((19.8..20.0).contains(&waits.at.x), "{waits:?}");
    assert_eq!(waits.ahead, Vec3::X, "it points where it went");

    let at = SubBlockPos::new(20 * U - 200, 8 * U, 8 * U);
    let id = FlightId(1);
    let how = FlightEnd::Block;
    flights.told(FlightEvent::Ended { id, at, how }, &items);
    for _ in 0..6 {
        flights.advance(FRAME, (&world, &blocks), &items);
    }
    assert_eq!(flights.drawn().count(), 0);
}

/// Both its ends in one message: it is seen going from one to the other.
#[test]
fn one_that_ended_at_once_is_seen_too() {
    let ((world, blocks), items) = (land(), items());
    let mut flights = Flights::default();
    flights.told(FlightEvent::Left(dart(1)), &items);
    let at = SubBlockPos::new(6 * U, 8 * U, 8 * U);
    let (id, how) = (FlightId(1), FlightEnd::Body);
    flights.told(FlightEvent::Ended { id, at, how }, &items);
    let mut furthest: f32 = 0.0;
    for _ in 0..10 {
        flights.advance(FRAME, (&world, &blocks), &items);
        furthest = flights
            .drawn()
            .map(|(_, one)| one.at.x)
            .fold(furthest, f32::max);
    }
    assert!((5.0..=6.0).contains(&furthest), "{furthest}");
    assert_eq!(flights.drawn().count(), 0);
}

/// The end of one may never come: it is not kept for ever.
#[test]
fn one_whose_end_is_never_told_goes_with_time() {
    let ((world, blocks), items) = (land(), items());
    let mut flights = Flights::default();
    flights.told(FlightEvent::Here(dart(1)), &items);
    assert!(flights.left.is_empty(), "it left before");
    for _ in 0..200 {
        flights.advance(FRAME, (&world, &blocks), &items);
    }
    assert_eq!(flights.drawn().count(), 0);
}

#[test]
fn what_cannot_be_is_left_out() {
    let items = items();
    let mut flights = Flights::default();
    let wrong = [
        Flying {
            projectile: 1,
            ..dart(1)
        },
        Flying {
            item: None,
            ..dart(2)
        },
        Flying {
            vel: SubBlockPos::new(i32::MIN, 0, 0),
            ..dart(3)
        },
        Flying {
            at: SubBlockPos::new(0, i32::MAX, 0),
            ..dart(4)
        },
    ];
    for one in wrong {
        flights.told(FlightEvent::Left(one), &items);
    }
    let (id, how) = (FlightId(9), FlightEnd::Late);
    let at = SubBlockPos::default();
    flights.told(FlightEvent::Ended { id, at, how }, &items);
    assert!(flights.drawn().next().is_none() && flights.left.is_empty());
}
