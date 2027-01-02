//! Commits that fail, a queue that is full, and a final save cut short.

use crate::realm::{MainState as _, RealmBlocks};
use std::time::{Duration, Instant};

use game_persistence::{
    ChunkKey, DbError, DbSettings, Outcome, RealmId, Reply, Request, RequestId, WorldDb,
};
use game_voxel::{BlockId, BlockPos, ChunkPos, ChunkRevision, LocalPos};

use super::{DUE_ONLY, WAIT, chunk_x, in_main, messages_of, messages_with, record};
use crate::test_support::{TempDir, WriteLock, uniform_checkpoint, wait_until};
use crate::world::save::*;

/// A failed commit leaves its chunks unconfirmed for good: never unloaded, never loaded over.
#[test]
fn a_failed_commit_leaves_its_chunks_unconfirmed() {
    let pos = chunk_x(0);
    let mut saves = ChunkSaves::default();
    saves.confirmations.sent(RequestId(4), vec![in_main(pos)]);
    saves.of_mut(RealmId::MAIN).mark_explored(chunk_x(1));
    assert!(saves.on_reply(&Reply {
        id: RequestId(4),
        result: Err(DbError::JournalHalted),
    }));
    assert!(saves.halted());
    assert!(saves.of(RealmId::MAIN).is_unconfirmed(pos));
    // Nothing more can be saved: an explored chunk is released (generated again identical).
    assert!(!saves.of(RealmId::MAIN).needs_first_save(chunk_x(1)));
    saves.of_mut(RealmId::MAIN).mark_explored(chunk_x(2));
    assert!(!saves.of(RealmId::MAIN).needs_first_save(chunk_x(2)));
}

#[test]
fn a_failed_commit_halts_the_saves_and_refuses_edits() {
    for result in [
        Err(DbError::JournalHalted),
        Err(DbError::InvalidBatch("bad".to_owned())),
        Ok(Outcome::Flushed),
    ] {
        let mut saves = ChunkSaves::default();
        saves.confirmations.sent(RequestId(7), Vec::new());
        assert!(saves.on_reply(&Reply {
            id: RequestId(7),
            result,
        }));
        assert!(saves.halted());
        assert!(!saves.accepts_edits());
        // Halted: nothing more is sent, and nothing is held for the final save.
        saves.of_mut(RealmId::MAIN).record(
            [record(BlockPos::new(0, 0, 0), 1)],
            DEFAULT_CHECKPOINT_EDITS,
            Tick(0),
        );
        assert!(!saves.has_unsent());
    }
}

/// A full request queue keeps the batch and refuses edits; once the writer catches up, the
/// kept batch goes first and edits are accepted again. The writer is stalled by a write lock
/// another connection holds.
#[test]
fn a_full_queue_keeps_the_batch_and_refuses_edits_until_the_writer_catches_up() {
    let temp = TempDir::new("saves", "full");
    let path = temp.db();
    let settings = DbSettings {
        busy_timeout: Duration::from_secs(20),
        queue_capacity: 1,
        ..DbSettings::default()
    };
    let WorldDb {
        mut client, writer, ..
    } = WorldDb::open(&path, settings).unwrap();
    let blocker = WriteLock::hold(&path);
    // The three chunks' bytes, whichever tick ends up carrying them.
    let mut messages = ChunkMessages::default();
    for x in 0..3 {
        messages
            .0
            .extend(messages_with(ChunkPos::new(x, 0, 0), 1, 0).0);
    }
    let mut saves = ChunkSaves::default();
    // Three ticks, one chunk each: the writer stalls on the first, the second fills the
    // queue, the third is refused and kept.
    for x in 0..3 {
        let pos = ChunkPos::new(x, 0, 0);
        saves.of_mut(RealmId::MAIN).record(
            [record(pos.block(LocalPos::new(0, 0, 0).unwrap()), 1)],
            DEFAULT_CHECKPOINT_EDITS,
            Tick(0),
        );
        saves.send(&mut client, &messages, DUE_ONLY);
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!saves.accepts_edits(), "behind: edits refused");
    assert!(saves.has_unsent());
    // Every chunk is unconfirmed: the first sent with its request, the last one unsent (in
    // the carried batch, or behind it).
    assert!(matches!(
        saves.confirmations.entry(in_main(chunk_x(0))),
        Some(Some(_))
    ));
    assert!(saves.of(RealmId::MAIN).is_unconfirmed(chunk_x(1)));
    assert_eq!(
        saves.confirmations.entry(in_main(chunk_x(2))),
        Some(None),
        "not sent"
    );

    blocker.release();
    // The replies make room; the kept batch goes first, then edits are accepted again.
    wait_until(WAIT, || {
        while let Some(reply) = client.try_recv().unwrap() {
            assert!(saves.on_reply(&reply), "{reply:?}");
        }
        saves.send(&mut client, &messages, DUE_ONLY);
        saves.accepts_edits()
    });
    // The carried batch is sent now: its chunk waits for that request.
    assert!(saves.of(RealmId::MAIN).is_unconfirmed(chunk_x(2)));
    wait_until(WAIT, || {
        while let Some(reply) = client.try_recv().unwrap() {
            assert!(saves.on_reply(&reply), "{reply:?}");
        }
        saves.confirmations.in_flight() == 0
    });
    assert!(!saves.halted());
    assert!((0..3).all(|x| !saves.of(RealmId::MAIN).is_unconfirmed(chunk_x(x))));
    writer.shutdown().unwrap();
}

/// An applied edit outside the saved world cannot be journaled: the saves halt, so its
/// chunk is never unloaded with the edit in memory only.
#[test]
fn an_edit_outside_the_saved_world_halts_the_saves() {
    let mut saves = ChunkSaves::default();
    saves.of_mut(RealmId::MAIN).record(
        [record(BlockPos::new(i32::MAX, 0, 0), 1)],
        DEFAULT_CHECKPOINT_EDITS,
        Tick(0),
    );
    assert!(saves.halted());
    assert!(!saves.accepts_edits());
    assert_eq!(saves.queued_edits(), 0);
}

#[test]
fn an_edited_chunk_without_bytes_halts_the_saves() {
    let mut saves = ChunkSaves::default();
    saves.of_mut(RealmId::MAIN).mark_explored(chunk_x(5));
    saves.of_mut(RealmId::MAIN).record(
        [record(BlockPos::new(0, 0, 0), 1)],
        DEFAULT_CHECKPOINT_EDITS,
        Tick(0),
    );
    // No cached message for the chunk: its checkpoint cannot be built.
    assert!(
        saves
            .take_batch(&ChunkMessages::default(), DUE_ONLY)
            .is_none()
    );
    assert!(saves.halted());
    assert!(!saves.accepts_edits());
    assert!(!saves.has_unsent());
    assert!(
        !saves.of(RealmId::MAIN).needs_first_save(chunk_x(5)),
        "a halt releases the first saves: nothing holds the chunk in memory"
    );
}

/// A tick commit that fails while the final save drains the replies halts the chunk saves,
/// as `drain_replies` does in the run: the next round of `FinalSave` sends nothing after it.
/// (Before, the final save read the replies without telling `ChunkSaves`.)
#[test]
fn a_commit_failed_during_the_final_save_halts_the_chunk_saves() {
    let temp = TempDir::new("saves", "final-drain");
    let WorldDb {
        mut client, writer, ..
    } = WorldDb::open(&temp.db(), DbSettings::default()).unwrap();
    let pos = ChunkPos::new(0, 0, 0);
    // The writer refuses this batch (two checkpoints of one chunk) and halts its journal, so
    // the tick commit after it fails.
    let checkpoint = |revision| uniform_checkpoint(pos, ChunkRevision(revision), BlockId(1));
    client
        .try_send(Request::CommitTick(TickBatch {
            checkpoints: vec![checkpoint(1), checkpoint(2)],
            ..Default::default()
        }))
        .unwrap();
    let mut saves = ChunkSaves::default();
    saves.of_mut(RealmId::MAIN).record(
        [record(pos.block(LocalPos::default()), 1)],
        DEFAULT_CHECKPOINT_EDITS,
        Tick(0),
    );
    saves.send_with(&messages_with(pos, 1, 4), DUE_ONLY, |request| {
        client.try_send(request)
    });
    assert!(!saves.halted());

    let mut app = App::new();
    app.insert_resource(WorldDatabase(client))
        .insert_resource(saves);
    let report = crate::shutdown::final_save(&mut app, Instant::now() + Duration::from_secs(10));
    assert!(!report.saved);
    assert!(
        app.world().resource::<ChunkSaves>().halted(),
        "the failed tick commit halted the saves"
    );
    drop(app);
    let _ = writer.shutdown();
}

/// Failed before: when the deadline of the final save passed with a batch the full
/// queue had refused, the log and the program's error said the rest was in the journal.
#[test]
fn a_final_save_that_could_not_send_everything_says_it_is_lost() {
    let temp = TempDir::new("saves", "final-unsent");
    let settings = DbSettings {
        busy_timeout: Duration::from_secs(20),
        queue_capacity: 1,
        ..DbSettings::default()
    };
    let WorldDb {
        mut client,
        loads,
        writer,
        ..
    } = WorldDb::open(&temp.db(), settings).unwrap();
    let lock = WriteLock::hold(&temp.db());
    // The writer took the first tick and waits for the lock once a second request fits.
    client
        .try_send(Request::CommitTick(TickBatch {
            checkpoints: vec![uniform_checkpoint(chunk_x(0), ChunkRevision(1), BlockId(1))],
            ..Default::default()
        }))
        .unwrap();
    wait_until(WAIT, || client.try_send(Request::Flush).is_ok());
    let mut saves = ChunkSaves::default();
    saves.of_mut(RealmId::MAIN).record(
        [record(chunk_x(1).block(LocalPos::default()), 1)],
        DEFAULT_CHECKPOINT_EDITS,
        Tick(0),
    );
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_systems(FinalSave, commit_chunk_saves)
        .init_resource::<WorldLimits>()
        .init_resource::<Tick>()
        .insert_resource(WorldDatabase(client))
        .init_main::<RealmBlocks>()
        .init_main::<StaleChunks>()
        .insert_main(messages_of([1]))
        .insert_resource(saves);
    let report = crate::shutdown::final_save(&mut app, Instant::now());
    assert!(!report.saved && report.lost, "{report:?}");
    assert!(report.next_start().contains("lost"), "{report:?}");
    drop(app);
    lock.release();
    let saved = |x| {
        let chunk = ChunkKey::main(chunk_x(x)).unwrap();
        loads.load_blocking(chunk).unwrap().is_some()
    };
    wait_until(WAIT, || saved(0));
    assert!(!saved(1), "never sent, and said so");
    writer.shutdown().unwrap();
}

/// Failed before: what a player had explored and the scheduler had not saved yet was left out when
/// the server stopped. It is made again identical, but in a world that later goes on with the land
/// of another version of the generator (ADR 0020).
#[test]
fn the_final_save_uses_its_time_left_for_explored_chunks() {
    let temp = TempDir::new("saves", "final-explored");
    // More than one round gives, through a queue of one.
    let chunks = 100;
    let limits = WorldLimits::default();
    assert!(limits.checkpoints_per_tick() < chunks as usize);
    let settings = DbSettings {
        queue_capacity: 1,
        ..DbSettings::default()
    };
    let WorldDb {
        client,
        loads,
        writer,
        ..
    } = WorldDb::open(&temp.db(), settings).unwrap();
    let mut saves = ChunkSaves::default();
    for x in 0..chunks {
        saves.of_mut(RealmId::MAIN).mark_explored(chunk_x(x));
    }
    // One of them left before it was saved: it holds nothing back.
    saves.of_mut(RealmId::MAIN).mark_explored(chunk_x(chunks));
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_systems(FinalSave, commit_chunk_saves)
        .insert_resource(limits)
        .init_resource::<Tick>()
        .insert_resource(WorldDatabase(client))
        .init_main::<RealmBlocks>()
        .init_main::<StaleChunks>()
        .insert_main(messages_of(0..chunks))
        .insert_resource(saves)
        .insert_resource(Stopping);
    let report = crate::shutdown::final_save(&mut app, Instant::now() + WAIT);
    assert!(report.saved, "{report:?}");
    drop(app);
    // Handed to the writer, which commits what is queued before it closes.
    let saved = |x| {
        let chunk = ChunkKey::main(chunk_x(x)).unwrap();
        loads.load_blocking(chunk).unwrap().is_some()
    };
    wait_until(WAIT, || (0..chunks).all(saved));
    assert!(!saved(chunks), "its bytes had left");
    writer.shutdown().unwrap();
}
