//! What is drawn while blocks are pushed: the cells they come to, their copies, one step after
//! another, and the bounds on what a server says.

use std::collections::BTreeSet;

use game_protocol::{BoundedList, FallenColumn, MAX_PUSHED_CELLS};
use game_voxel::{ChunkPos, ChunkStorage};

use super::*;
use crate::terrain::fall::columns::{
    DropPiece, MAX_DROP_PIECES, MAX_DROPS, MAX_LANDING_CELLS, Trip, drop_time,
};

const STONE: BlockId = BlockId(1);
const REED: BlockId = BlockId(2);
const WATER: BlockId = BlockId(3);
const MOVER: BlockId = BlockId(4);
const HEAD: BlockId = BlockId(5);
const NOW: Duration = Duration::from_secs(5);

/// A cell of the line the blocks are pushed along; the mover is at 5.
fn on(x: i32) -> BlockPos {
    BlockPos::new(x, 5, 5)
}

/// A chunk of air holding `cells` of the line.
fn world(cells: &[(i32, BlockId)]) -> VoxelWorld {
    let mut world = VoxelWorld::default();
    world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    for &(x, block) in cells {
        world.set_block(on(x), block).unwrap();
    }
    world
}

/// A push by the mover at 5, over three ticks, of what is at `left`.
fn push(toward: Face, out: BlockId, left: &[i32]) -> BlockPush {
    let left = left.iter().map(|&x| on(x));
    BlockPush::new(on(5), toward, 3, out, left).unwrap()
}

fn time() -> Duration {
    TICK_DURATION * 3
}

/// Opens `push` at `now`, each cell lit by its `x`, and dark where `world` has a stone. The chunks
/// to mesh again.
fn open(
    drops: &mut Drops,
    push: &BlockPush,
    world: &VoxelWorld,
    now: Duration,
) -> BTreeSet<ChunkPos> {
    let light = |pos: BlockPos| {
        let dark = world.block(pos)? == STONE;
        let sky = if dark {
            0
        } else {
            u8::try_from(pos.x % 16).ok()?
        };
        Some([0, 0, 0, sky])
    };
    drops.open_push(push, world, light, now, &FallSettings::default());
    drops.leaving().clone()
}

/// How the cells of the line are drawn otherwise than the world has them.
fn shown(drops: &Drops) -> Vec<(i32, BlockId, BlockId)> {
    let mut shown: Vec<_> = drops
        .around(ChunkPos::new(0, 0, 0))
        .into_iter()
        .map(|shown| (shown.pos.x, shown.cell.first, shown.fluid))
        .collect();
    shown.sort_unstable();
    shown
}

/// The copies: the cells they leave, by `x`, and their trip.
fn copies(drops: &Drops) -> Vec<(Vec<(i32, BlockId)>, Trip)> {
    let of = |piece: &DropPiece| {
        let cells = piece.cells.iter().map(|(at, cell)| (at.x, cell.first));
        (cells.collect(), piece.trip)
    };
    drops.pieces().map(of).collect()
}

fn side(toward: Face, start: Duration) -> Trip {
    Trip {
        way: Way::Side(toward),
        start,
        duration: time(),
    }
}

const AIR: BlockId = BlockId::AIR;

/// Out: the head comes out of the mover, the block before it goes with it, and what it crushed
/// stays until it is there. Back: the head goes into the mover, drawn out until then, and what it
/// pulls comes after it.
#[test]
fn a_push_slides_what_goes() {
    let mut out = world(&[(5, MOVER), (6, STONE), (7, REED)]);
    let mut drops = Drops::default();
    let drawn = open(&mut drops, &push(Face::PosX, HEAD, &[6, 5]), &out, NOW);
    assert_eq!(drawn, BTreeSet::from([ChunkPos::new(0, 0, 0)]));
    assert_eq!(shown(&drops), [(6, AIR, AIR), (7, REED, AIR)]);
    let there = side(Face::PosX, NOW);
    assert_eq!(copies(&drops), [(vec![(5, HEAD), (6, STONE)], there)]);
    // Lit by what is beside the line: the brightest is the cell it comes to.
    assert!(drops.pieces().all(|piece| piece.light == [0, 0, 0, 7]));
    let early = NOW + time() - Duration::from_millis(1);
    assert!(drops.land(early).is_empty());
    let meshed = drops.land(NOW + time());
    assert_eq!(meshed, BTreeSet::from([ChunkPos::new(0, 0, 0)]));
    assert!(drops.is_calm());

    out.set_fluid(on(8), WATER).unwrap();
    let mut drops = Drops::default();
    open(&mut drops, &push(Face::PosX, AIR, &[7]), &out, NOW);
    assert_eq!(shown(&drops), [(8, AIR, WATER)]);

    let back = world(&[(5, MOVER), (6, HEAD), (7, STONE)]);
    let mut drops = Drops::default();
    open(&mut drops, &push(Face::NegX, AIR, &[7, 6]), &back, NOW);
    assert_eq!(shown(&drops), [(5, MOVER, AIR), (6, AIR, AIR)]);
    let there = side(Face::NegX, NOW);
    assert_eq!(copies(&drops), [(vec![(6, HEAD), (7, STONE)], there)]);
}

/// A step that comes before the copies of the last one are there: its copies leave from where those
/// go, when they get there; what they crushed on the way is gone.
#[test]
fn a_step_follows_the_one_before() {
    let mut world = world(&[(5, MOVER), (6, STONE), (7, REED)]);
    let mut drops = Drops::default();
    open(&mut drops, &push(Face::PosX, HEAD, &[6, 5]), &world, NOW);
    world.set_block(on(6), HEAD).unwrap();
    world.set_block(on(7), STONE).unwrap();
    let early = NOW + TICK_DURATION * 2;
    open(&mut drops, &push(Face::PosX, AIR, &[7, 6]), &world, early);
    let (first, second) = (side(Face::PosX, NOW), side(Face::PosX, NOW + time()));
    assert_eq!(
        copies(&drops),
        [
            (vec![(5, HEAD), (6, STONE)], first),
            (vec![(6, HEAD), (7, STONE)], second),
        ]
    );
    assert_eq!(shown(&drops), [(6, AIR, AIR), (7, AIR, AIR), (8, AIR, AIR)]);
    drops.land(NOW + time());
    assert_eq!(shown(&drops), [(7, AIR, AIR), (8, AIR, AIR)]);
    drops.land(NOW + time() * 2);
    assert!(drops.is_calm());

    // Late, it leaves at once.
    let late = NOW + time() * 3;
    let mut drops = Drops::default();
    open(&mut drops, &push(Face::PosX, HEAD, &[5]), &world, NOW);
    open(&mut drops, &push(Face::PosX, AIR, &[7, 6]), &world, late);
    assert!(copies(&drops).iter().any(|(_, trip)| trip.start == late));
}

/// A block at rest that joins a step told early waits for the others where it is, drawn all along;
/// those whose last copy is not there yet are drawn once it is.
#[test]
fn what_joins_a_step_is_drawn_while_it_waits() {
    let mut world = world(&[(5, MOVER), (6, STONE), (8, REED)]);
    let mut drops = Drops::default();
    open(&mut drops, &push(Face::PosX, HEAD, &[6, 5]), &world, NOW);
    world.set_block(on(6), HEAD).unwrap();
    world.set_block(on(7), STONE).unwrap();
    drops.told_all();
    drops.forget_pieces();
    let early = NOW + TICK_DURATION * 2;
    let next = push(Face::PosX, AIR, &[8, 7, 6]);
    open(&mut drops, &next, &world, early);
    let there = NOW + time();
    let seen = drops.pieces().map(|piece| {
        let cells: Vec<i32> = piece.cells.iter().map(|(at, _)| at.x).collect();
        (cells, piece.seen, piece.trip.start)
    });
    let expected = [(vec![8], early, there), (vec![6, 7], there, there)];
    assert_eq!(seen.collect::<Vec<_>>(), expected);
}

/// What is told before the changes follows what was told before it: a block comes down where a push
/// has just left the place, and one pushed over nothing comes down from where it was pushed to.
#[test]
fn a_fall_follows_the_push_told_before_it() {
    let over = BlockPos { y: 6, ..on(7) };
    let fall = |drops: &mut Drops, world: &VoxelWorld, bottom: BlockPos, distance: u16| {
        let column = FallenColumn {
            bottom,
            height: 1,
            distance,
        };
        let settings = FallSettings::default();
        drops.open_column(column, &[column], world, |_| None, NOW, &settings);
    };

    let mut pulled = world(&[(5, MOVER), (6, HEAD), (7, STONE)]);
    pulled.set_block(over, REED).unwrap();
    let mut drops = Drops::default();
    open(&mut drops, &push(Face::NegX, AIR, &[7, 6]), &pulled, NOW);
    fall(&mut drops, &pulled, over, 1);
    assert_eq!(
        shown(&drops),
        [(5, MOVER, AIR), (6, AIR, AIR), (7, AIR, AIR)]
    );
    assert!(drops.pieces().all(|piece| piece.trip.start == NOW));

    let edge = world(&[(5, MOVER), (6, STONE)]);
    let mut drops = Drops::default();
    open(&mut drops, &push(Face::PosX, HEAD, &[6, 5]), &edge, NOW);
    fall(&mut drops, &edge, on(7), 3);
    let there = NOW + time();
    let down = drops
        .pieces()
        .find(|piece| piece.trip.way == Way::Down(3))
        .unwrap();
    assert_eq!(down.cells, [(on(7), Cell::single(STONE))]);
    assert_eq!((down.trip.start, down.seen), (there, there));

    // Once the changes are there, what is told next is of the world they made.
    drops.told_all();
    let mut after = Drops::default();
    fall(&mut after, &edge, on(7), 3);
    fall(&mut drops, &edge, on(7), 2);
    assert!(after.is_calm());
    assert!(drops.pieces().all(|piece| piece.trip.way != Way::Down(2)));
}

/// The copies on their way are bounded, however long the server says they take, and there is room
/// again once they are there.
#[test]
fn the_copies_on_their_way_are_bounded() {
    let mut full = VoxelWorld::default();
    full.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::Uniform(STONE));
    let mut drops = Drops::default();
    let mut slide = |step: i32, now: Duration| {
        let at = BlockPos::new(step % 16 * 2, step / 256, step / 16 % 16 * 2);
        let push = BlockPush::new(at, Face::PosX, 300, AIR, [at]).unwrap();
        open(&mut drops, &push, &full, now);
        let copies = drops.pieces().count();
        drops.forget_pieces();
        drops.told_all();
        copies
    };
    let copies: usize = (0..700).map(|step| slide(step, NOW)).sum();
    assert_eq!(copies, MAX_DROPS);
    assert_eq!(slide(701, NOW + MAX_SLIDE), 1);
}

/// Whatever the server says, what is tracked and meshed is bounded, and a push of nothing, of a cell
/// not held or out of the world changes no picture.
#[test]
fn what_a_server_says_of_a_push_is_bounded() {
    let mut full = VoxelWorld::default();
    for x in 0..8 {
        full.insert_chunk(ChunkPos::new(x, 0, 0), ChunkStorage::Uniform(STONE));
    }
    let mut drops = Drops::default();
    for step in 0..2_000_i32 {
        let mover = BlockPos::new(step % 256, step % 32, step % 7);
        let cells = (0..64).map(|z| BlockPos::new(mover.x, mover.y, z % 32));
        let toward = Face::ALL[usize::try_from(step % 6).unwrap()];
        let ticks = u16::try_from(step % 5).unwrap();
        let push = BlockPush::new(mover, toward, ticks, HEAD, cells).unwrap();
        open(&mut drops, &push, &full, NOW);
        drops.told_all();
        assert!(drops.pieces().count() <= MAX_DROP_PIECES);
        let landing: usize = (0..8)
            .step_by(3)
            .map(|x| drops.around(ChunkPos::new(x, 0, 0)).len())
            .sum();
        assert!(landing <= MAX_LANDING_CELLS);
        drops.forget_pieces();
    }
    assert!(!drops.is_calm());
    drops.land(NOW + Duration::from_secs(3_600));
    assert!(drops.is_calm());

    let mut drops = Drops::default();
    let odd = |mover: BlockPos, cells: Vec<[i8; 3]>| BlockPush {
        mover,
        toward: Face::PosY,
        ticks: 0,
        out: AIR,
        cells: BoundedList::new(cells).unwrap(),
    };
    for push in [
        odd(on(5), Vec::new()),
        odd(on(5), vec![[0, 127, 0]]),
        odd(
            BlockPos::new(i32::MAX, i32::MIN, i32::MAX),
            vec![[127; 3], [0; 3]],
        ),
        odd(BlockPos::new(-900, 0, 0), vec![[0; 3]; MAX_PUSHED_CELLS]),
    ] {
        open(&mut drops, &push, &full, NOW);
        assert!(drops.is_calm() && copies(&drops).is_empty(), "{push:?}");
    }
    // The same cell many times is one copy, and the longest way is bounded.
    let push = BlockPush {
        ticks: u16::MAX,
        ..odd(on(5), vec![[1, 2, 3]; MAX_PUSHED_CELLS])
    };
    open(&mut drops, &push, &full, NOW);
    let copies = copies(&drops);
    assert_eq!((copies.len(), copies[0].0.len()), (1, 1));
    assert_eq!(copies[0].1.duration, MAX_SLIDE);

    // The same block pushed to and fro for ever: its copies do not queue for ever.
    let mut drops = Drops::default();
    let mut last = NOW;
    for step in 0..2_000 {
        let toward = [Face::PosX, Face::NegX][step % 2];
        let at = [6, 7][step % 2];
        open(&mut drops, &push_one(toward, at), &full, NOW);
        drops.told_all();
        let starts = drops.pieces().map(|piece| piece.trip.start);
        last = starts.fold(last, Duration::max);
        drops.forget_pieces();
    }
    let longest = drop_time(u16::MAX, &FallSettings::default());
    assert!(last <= NOW + longest * 8);
}

/// A push of the block at `x` alone.
fn push_one(toward: Face, x: i32) -> BlockPush {
    push(toward, AIR, &[x])
}
