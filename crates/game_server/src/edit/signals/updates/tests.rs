//! What waits to be looked at: bounded, and gone with its chunk.

use super::*;

const HERE: ChunkPos = ChunkPos::new(0, 0, 0);
const CHUNK: i32 = game_voxel::CHUNK_SIZE;

fn at(x: i32) -> BlockPos {
    BlockPos::new(x, 0, 0)
}

/// What is taken of `HERE` at the tick 0.
fn take(updates: &mut SignalUpdates) -> Vec<(BlockPos, u16)> {
    updates.take(HERE, 0).0
}

#[test]
fn one_carrier_waits_once_from_the_fewest_rules() {
    let mut updates = SignalUpdates::default();
    updates.add(at(1), 4);
    updates.add(at(1), 2);
    updates.add(at(1), 3);
    assert_eq!(updates.len(), 1);
    assert_eq!(take(&mut updates), [(at(1), 2)]);
    assert!(updates.is_empty() && updates.chunks(0, |_| true).is_empty());

    let there = ChunkPos::new(1, 0, 0);
    updates.park(at(1), 2, Some(there));
    assert_eq!((updates.len(), updates.parked()), (0, 1));
    assert!(updates.integrated(there, &[], |_| None).is_empty());
    assert_eq!((updates.len(), updates.parked()), (1, 0));
    assert_eq!(take(&mut updates), [(at(1), 2)]);
    // Asked again while it waits: it waits no more, and is looked at once.
    updates.park(at(1), 2, Some(there));
    updates.add(at(1), 4);
    assert_eq!((updates.len(), updates.parked()), (1, 0));
    updates.integrated(there, &[], |_| None);
    assert_eq!(take(&mut updates), [(at(1), 2)]);
    assert!(updates.chunks.is_empty() && updates.awaited.is_empty());
}

/// Half as many are taken together while they are too many, one in the end, and as many as before once
/// they are not; nothing of it lasts once the chunk has none, nor weighs on another.
#[test]
fn fewer_are_taken_until_one_is() {
    let mut updates = SignalUpdates::default();
    for x in 0..CHUNK {
        for z in 0..CHUNK {
            updates.add(BlockPos::new(x, 0, z), 0);
        }
    }
    let there = ChunkPos::new(1, 0, 0);
    for x in 0..10 {
        updates.add(at(CHUNK + x), 0);
    }
    let mut taken = take(&mut updates);
    assert_eq!(taken.len(), MOST_TOGETHER);
    while taken.len() > 1 {
        let before = taken.len();
        updates.split(HERE, &taken);
        taken = take(&mut updates);
        assert_eq!(taken.len(), before / 2);
    }
    updates.split(HERE, &taken);
    assert_eq!(take(&mut updates).len(), 1);
    updates.take_more(HERE);
    assert_eq!(take(&mut updates).len(), 2);
    assert_eq!(updates.take(there, 0).0.len(), 10);
}

/// Few that empty their chunk each time they are taken are split all the same.
#[test]
fn a_few_are_split_too() {
    let mut updates = SignalUpdates::default();
    for x in 0..3 {
        updates.add(at(x), 0);
    }
    let taken = take(&mut updates);
    updates.split(HERE, &taken);
    assert_eq!(updates.take(HERE, 0), (vec![(at(0), 0)], true));
}

/// What waits for a chunk or for a change is woken by what changes in reach, not farther.
#[test]
fn a_change_in_reach_wakes_what_waits() {
    let mut updates = SignalUpdates::default();
    updates.park(at(1), 0, Some(ChunkPos::new(-1, 0, 0)));
    updates.refuse(at(2), 0, 10);
    updates.wake(&BTreeSet::from([ChunkPos::new(2, 0, 0)]));
    assert_eq!((updates.len(), updates.parked()), (0, 2));
    updates.wake(&BTreeSet::from([ChunkPos::new(1, 1, 0)]));
    assert_eq!((updates.len(), updates.parked()), (2, 0));
}

#[test]
fn no_more_wait_than_may() {
    let mut updates = SignalUpdates::default();
    for at in LocalPos::all() {
        updates.add(HERE.block(at), 0);
    }
    let cells = LocalPos::all().count();
    assert_eq!(updates.len(), MAX_WAITING_SIGNALS_PER_CHUNK);
    let past = cells - MAX_WAITING_SIGNALS_PER_CHUNK;
    assert_eq!(updates.dropped, past as u64);
    // One known already is no more.
    updates.add(at(0), 0);
    assert_eq!(updates.dropped, past as u64);
}

/// What waits in a chunk goes with it, whatever it waits for; what waits for it stays.
#[test]
fn a_chunk_that_leaves_takes_its_own() {
    let mut updates = SignalUpdates::default();
    let there = ChunkPos::new(-1, 0, 0);
    updates.add(at(3), 0);
    updates.hold(at(5), 0, 9);
    updates.park(at(4), 0, Some(there));
    updates.refuse(at(6), 0, 10);
    updates.park(at(-3), 0, Some(HERE));
    updates.unloaded(HERE);
    assert_eq!((updates.len(), updates.parked()), (0, 1));
    updates.unloaded(there);
    assert_eq!((updates.len(), updates.parked()), (0, 0));
    assert!(updates.chunks.is_empty() && updates.awaited.is_empty());
}

/// What waits for room holds nothing else of its chunk.
#[test]
fn what_is_held_is_served_when_its_time_comes() {
    let mut updates = SignalUpdates::default();
    updates.hold(at(1), 0, 12);
    assert!(updates.chunks(11, |_| true).is_empty());
    updates.add(at(2), 0);
    assert_eq!(updates.chunks(11, |_| true), [HERE]);
    assert!(updates.chunks(11, |_| false).is_empty(), "no one looks");
    assert_eq!(updates.take(HERE, 11), (vec![(at(2), 0)], false));
    assert_eq!(updates.chunks(12, |_| true), [HERE]);
    assert_eq!(updates.take(HERE, 12), (vec![(at(1), 0)], false));
    updates.hold(at(1), 0, 12);
    updates.settled(&[at(1), at(2)]);
    assert!(updates.is_empty() && updates.chunks.is_empty());
}
