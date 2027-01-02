//! What was recorded by a moment is told to be on disk once its own batch is, whatever goes before and after it: a server
//! whose players build without end never has everything confirmed.

use game_persistence::{OwedGive, OwedWhat, SendError};

use super::*;

/// A tick of `saves`, whose batch goes as the request `id`, or finds the queue full.
fn tick(saves: &mut ChunkSaves, id: Option<u64>) {
    saves.send_with(&messages_of([]), DUE_ONLY, |request| match id {
        Some(id) => Ok(RequestId(id)),
        None => Err(SendError::Full(Box::new(request))),
    });
}

/// Something of no chunk that is asked after: what the blocks of the chunk `x` owe.
fn owes(saves: &mut ChunkSaves, x: i32) {
    let give = OwedGive {
        local: LocalPos::default(),
        what: OwedWhat::Container,
    };
    saves
        .of_mut(RealmId::MAIN)
        .record_owed(chunk_x(x), vec![give]);
}

#[test]
fn a_mark_is_kept_once_its_batch_is_answered() {
    let mut saves = ChunkSaves::default();
    owes(&mut saves, 0);
    let mark = saves.mark();
    assert!(!saves.is_kept(mark), "still in the tick's rows");
    tick(&mut saves, Some(1));
    assert!(!saves.is_kept(mark), "on its way");
    // Another tick's goes on, and is not waited for.
    owes(&mut saves, 1);
    tick(&mut saves, Some(2));
    saves.on_reply(&committed(1, &[]));
    assert!(saves.is_kept(mark));
    assert!(
        !saves.is_kept(saves.mark()),
        "the turn of this tick is to come"
    );
}

/// Nothing to save in a tick is a turn too.
#[test]
fn a_mark_with_nothing_to_save_is_kept_at_the_next_tick() {
    let mut saves = ChunkSaves::default();
    let mark = saves.mark();
    assert!(!saves.is_kept(mark));
    tick(&mut saves, None);
    assert!(saves.is_kept(mark));
}

/// What was recorded while a batch waited for room goes after it: neither is told to be on disk before.
#[test]
fn a_mark_waits_for_the_batch_that_had_no_room() {
    let mut saves = ChunkSaves::default();
    owes(&mut saves, 0);
    let first = saves.mark();
    tick(&mut saves, None);
    assert!(!saves.is_kept(first), "it waits for room");
    owes(&mut saves, 1);
    let second = saves.mark();
    tick(&mut saves, Some(1));
    assert!(!saves.is_kept(first) && !saves.is_kept(second));
    saves.on_reply(&committed(1, &[]));
    assert!(saves.is_kept(first));
    assert!(!saves.is_kept(second), "its turn is the next");
    tick(&mut saves, Some(2));
    assert!(!saves.is_kept(second));
    saves.on_reply(&committed(2, &[]));
    assert!(saves.is_kept(second));
}

/// What was lost is not told to be kept.
#[test]
fn no_mark_is_kept_once_the_saves_halted() {
    let mut saves = ChunkSaves::default();
    owes(&mut saves, 0);
    let mark = saves.mark();
    tick(&mut saves, Some(1));
    saves.on_reply(&committed(1, &[]));
    assert!(saves.is_kept(mark));
    saves.halt("a test");
    assert!(!saves.is_kept(mark));
}
