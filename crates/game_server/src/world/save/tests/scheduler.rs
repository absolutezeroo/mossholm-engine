//! The checkpoint scheduler: its classes, their order, its budget, and the chunks waiting to
//! unload.

use crate::mechanisms::EditRecord;
use crate::realm::{MainState as _, RealmBlocks};
use std::collections::BTreeSet;

use game_persistence::{ChunkKey, DbSettings, RealmId, RequestId, StoredChunk, WorldDb};
use game_voxel::{ChunkPos, ChunkRevision, LocalPos};

use super::{WAIT, checkpointed, chunk_x, in_main, messages_of, messages_with, record};
use crate::test_support::{TempDir, wait_until};
use crate::world::save::*;

/// `chunk_checkpoint_age_ticks` in the scheduler tests.
const AGE: u32 = 100;

pub(super) fn scheduler(budget: usize, max_journal_rows: usize, now: u32) -> SaveSchedule {
    SaveSchedule {
        budget,
        age_ticks: AGE,
        max_journal_rows,
        now: Tick(now),
        clock: None,
    }
}

/// A due checkpoint goes outside the budget; then the optional ones, class by class: the
/// unload sweep's wait, the longest journals past the global cap (until back under it), old
/// journals, then first saves; never two of one chunk in a batch (the writer refuses it).
#[test]
fn optional_checkpoints_follow_the_class_order_within_the_budget() {
    let messages = messages_of(0..8);
    let mut saves = ChunkSaves::default();
    // 3: its journal, read back at load (tick 0), is old by tick AGE + 1.
    saves.of_mut(RealmId::MAIN).mark_on_disk(chunk_x(3), 5);
    // 2: the longest journal (also old).
    saves.of_mut(RealmId::MAIN).mark_on_disk(chunk_x(2), 50);
    // 1: explored, and the unload sweep waits for it.
    saves.of_mut(RealmId::MAIN).mark_explored(chunk_x(1));
    assert!(
        saves
            .of_mut(RealmId::MAIN)
            .wants_unload(chunk_x(1), usize::MAX)
    );
    // 4 and 5: explored.
    saves.of_mut(RealmId::MAIN).mark_explored(chunk_x(4));
    saves.of_mut(RealmId::MAIN).mark_explored(chunk_x(5));
    // 0: explored, then edited: its first edit makes its checkpoint due.
    saves.of_mut(RealmId::MAIN).mark_explored(chunk_x(0));
    saves.of_mut(RealmId::MAIN).record(
        [record(chunk_x(0).block(LocalPos::new(0, 0, 0).unwrap()), 1)],
        DEFAULT_CHECKPOINT_EDITS,
        Tick(AGE + 1),
    );
    assert_eq!(saves.journal.total(), 56);

    let batch = saves
        .take_batch(&messages, scheduler(3, 10, AGE + 1))
        .unwrap();
    assert_eq!(
        checkpointed(&batch),
        [chunk_x(0), chunk_x(1), chunk_x(2), chunk_x(3)],
        "due, then one per class within a budget of 3"
    );
    assert_eq!(saves.journal.total(), 0);
    assert!(
        saves.of(RealmId::MAIN).needs_first_save(chunk_x(4))
            && saves.of(RealmId::MAIN).needs_first_save(chunk_x(5))
    );
    assert_eq!(saves.first_saves.waiting_len(), 0);
    // Every checkpointed chunk waits for this batch's request.
    assert!((0..4).all(|x| saves.confirmations.entry(in_main(chunk_x(x))) == Some(None)));

    let batch = saves
        .take_batch(&messages, scheduler(3, 10, AGE + 2))
        .unwrap();
    assert_eq!(
        checkpointed(&batch),
        [chunk_x(4), chunk_x(5)],
        "first saves"
    );
    assert!(
        saves
            .take_batch(&messages, scheduler(3, 10, AGE + 3))
            .is_none(),
        "nothing left to save"
    );
}

/// Whatever the classes a chunk falls in (due, longest and oldest journal, explored), a
/// batch never holds two checkpoints of it, and the budget is never exceeded.
#[test]
fn a_batch_never_holds_two_checkpoints_of_a_chunk() {
    let messages = messages_of(0..40);
    let mut saves = ChunkSaves::default();
    for x in 0..40 {
        saves
            .of_mut(RealmId::MAIN)
            .mark_on_disk(chunk_x(x), 10 + x as usize);
    }
    // Every chunk edited at the threshold: all due, all long, all old.
    let edits: Vec<EditRecord> = (0..40)
        .map(|x| record(chunk_x(x).block(LocalPos::new(0, 0, 0).unwrap()), 1))
        .collect();
    saves.of_mut(RealmId::MAIN).record(edits, 1, Tick(AGE + 1));
    for x in 40..60 {
        saves.of_mut(RealmId::MAIN).mark_explored(chunk_x(x));
    }
    let messages = ChunkMessages(
        messages
            .0
            .into_iter()
            .chain(messages_of(40..60).0)
            .collect(),
    );
    let batch = saves
        .take_batch(&messages, scheduler(5, 10, AGE + 1))
        .unwrap();
    let chunks = checkpointed(&batch);
    let unique: BTreeSet<ChunkPos> = chunks.iter().copied().collect();
    assert_eq!(unique.len(), chunks.len(), "{chunks:?}");
    assert_eq!(
        chunks.len(),
        40 + 5,
        "40 due, then a budget of 5 first saves"
    );
}

/// While the server stops, no optional checkpoint is scheduled (not even the first save of a
/// chunk the unload sweep waits for, nor an old journal's), and the final save is never held
/// back by them.
#[test]
fn nothing_optional_is_scheduled_while_the_server_stops() {
    let messages = messages_of(0..2);
    let mut saves = ChunkSaves::default();
    saves.of_mut(RealmId::MAIN).mark_explored(chunk_x(0));
    saves.of_mut(RealmId::MAIN).mark_explored(chunk_x(1));
    assert!(
        saves
            .of_mut(RealmId::MAIN)
            .wants_unload(chunk_x(1), usize::MAX)
    );
    assert!(
        !saves.has_unsent(),
        "optional saves never hold the final save"
    );
    let limits = WorldLimits {
        checkpoint_age_ticks: 1,
        ..WorldLimits::default()
    };
    let stopping = SaveSchedule::of(&limits, Tick(100), None, true);
    assert_eq!(stopping.budget, 0);
    assert_eq!(
        SaveSchedule::of(&limits, Tick(100), None, false).budget,
        limits.checkpoints_per_tick()
    );
    assert!(saves.take_batch(&messages, stopping).is_none());
    assert!(
        saves.of(RealmId::MAIN).needs_first_save(chunk_x(0))
            && saves.of(RealmId::MAIN).needs_first_save(chunk_x(1))
    );
    let batch = saves
        .take_batch(&messages, scheduler(8, usize::MAX, 0))
        .unwrap();
    assert_eq!(
        checkpointed(&batch),
        [chunk_x(1), chunk_x(0)],
        "the waited one first"
    );
    assert!(
        !saves.of(RealmId::MAIN).needs_first_save(chunk_x(0))
            && !saves.of(RealmId::MAIN).needs_first_save(chunk_x(1))
    );
}

/// Past `max_journal_rows`, the chunks with the most rows get checkpoints first, until the
/// total is back under the cap.
#[test]
fn past_the_global_cap_the_longest_journals_go_first() {
    let messages = messages_of(0..3);
    let mut saves = ChunkSaves::default();
    saves.of_mut(RealmId::MAIN).mark_on_disk(chunk_x(0), 200);
    saves.of_mut(RealmId::MAIN).mark_on_disk(chunk_x(1), 600);
    saves.of_mut(RealmId::MAIN).mark_on_disk(chunk_x(2), 300);
    // Young journals (age rule off): only the cap applies.
    let batch = saves.take_batch(&messages, scheduler(8, 500, 0)).unwrap();
    assert_eq!(checkpointed(&batch), [chunk_x(1)], "1,100 rows, then 500");
    assert_eq!(saves.journal.total(), 500);
    assert!(saves.take_batch(&messages, scheduler(8, 500, 0)).is_none());
    let batch = saves.take_batch(&messages, scheduler(8, 100, 0)).unwrap();
    assert_eq!(checkpointed(&batch), [chunk_x(2), chunk_x(0)]);
    assert_eq!(saves.journal.total(), 0);
}

/// A journal older than `chunk_checkpoint_age_ticks` gets a checkpoint, ticks compared with
/// wrapping arithmetic (the tick wraps after years); old journals beyond the budget go in the
/// next ticks, oldest first (the head of the age order).
#[test]
fn old_journals_get_checkpoints_across_a_tick_wrap() {
    let messages = messages_of(0..3);
    let mut saves = ChunkSaves::default();
    for x in 0..3 {
        saves.of_mut(RealmId::MAIN).mark_on_disk(chunk_x(x), 0);
    }
    let start = u32::MAX - 5;
    let edits: Vec<EditRecord> = (0..3)
        .map(|x| record(chunk_x(x).block(LocalPos::new(0, 0, 0).unwrap()), 1))
        .collect();
    saves
        .of_mut(RealmId::MAIN)
        .record(edits, DEFAULT_CHECKPOINT_EDITS, Tick(start));
    let batch = saves
        .take_batch(&messages, scheduler(2, usize::MAX, start))
        .unwrap();
    assert!(batch.checkpoints.is_empty(), "the rows only: young");
    let just_young = start.wrapping_add(AGE - 1);
    assert!(
        saves
            .take_batch(&messages, scheduler(2, usize::MAX, just_young))
            .is_none(),
        "{} ticks old",
        AGE - 1
    );
    let old = start.wrapping_add(AGE);
    assert!(old < start, "the tick wrapped");
    let batch = saves
        .take_batch(&messages, scheduler(2, usize::MAX, old))
        .unwrap();
    assert_eq!(
        checkpointed(&batch),
        [chunk_x(0), chunk_x(1)],
        "budget of 2"
    );
    let batch = saves
        .take_batch(&messages, scheduler(2, usize::MAX, old.wrapping_add(1)))
        .unwrap();
    assert_eq!(checkpointed(&batch), [chunk_x(2)], "then the next one");
}

/// An unloaded chunk leaves the scheduler: its rows leave the global count, it gets no first
/// save; one the scheduler finds without bytes (not loaded) is forgotten.
#[test]
fn forgotten_chunks_leave_the_scheduler() {
    let messages = messages_of(0..3);
    let mut saves = ChunkSaves::default();
    saves.of_mut(RealmId::MAIN).mark_on_disk(chunk_x(0), 7);
    saves.of_mut(RealmId::MAIN).mark_explored(chunk_x(1));
    assert!(
        saves
            .of_mut(RealmId::MAIN)
            .wants_unload(chunk_x(1), usize::MAX)
    );
    assert_eq!(saves.journal.total(), 7);
    saves.of_mut(RealmId::MAIN).forget(chunk_x(0));
    saves.of_mut(RealmId::MAIN).forget(chunk_x(1));
    assert_eq!(saves.journal.total(), 0);
    assert!(saves.journal.dirty_len() == 0 && saves.first_saves.waiting_len() == 0);
    assert!(!saves.of(RealmId::MAIN).needs_first_save(chunk_x(1)));
    assert!(
        saves
            .take_batch(&messages, scheduler(8, MIN_JOURNAL_ROWS, AGE * 2))
            .is_none()
    );
    // Explored, then gone from the cache without a `forget`: dropped when met.
    saves.of_mut(RealmId::MAIN).mark_explored(chunk_x(9));
    assert!(
        saves
            .take_batch(&messages, scheduler(8, MIN_JOURNAL_ROWS, 0))
            .is_none()
    );
    assert!(!saves.of(RealmId::MAIN).needs_first_save(chunk_x(9)));
}

/// A chunk only waiting for its confirmation needs nothing from the scheduler: the unload
/// sweep's wish is recorded only for a chunk that still needs its first save.
#[test]
fn only_a_chunk_needing_its_first_save_waits_in_the_unload_class() {
    let mut saves = ChunkSaves::default();
    saves
        .confirmations
        .sent(RequestId(1), vec![in_main(chunk_x(0))]);
    assert!(
        !saves
            .of_mut(RealmId::MAIN)
            .wants_unload(chunk_x(0), usize::MAX),
        "no first save to wait for (the sweep checks `is_unconfirmed` itself)"
    );
    assert_eq!(saves.first_saves.waiting_len(), 0);
    saves.of_mut(RealmId::MAIN).mark_explored(chunk_x(1));
    assert!(
        saves
            .of_mut(RealmId::MAIN)
            .wants_unload(chunk_x(1), usize::MAX)
    );
    assert!(saves.first_saves.is_waiting(in_main(chunk_x(1))));
}

/// Past `max_unload_waits` chunks held for their first save, an explored chunk the unload
/// sweep wants is released (counted) and unloads unsaved; one already waiting keeps waiting.
#[test]
fn explored_chunks_past_the_wait_cap_unload_unsaved() {
    let mut saves = ChunkSaves::default();
    for x in 0..3 {
        saves.of_mut(RealmId::MAIN).mark_explored(chunk_x(x));
    }
    assert!(saves.of_mut(RealmId::MAIN).wants_unload(chunk_x(0), 2));
    assert!(saves.of_mut(RealmId::MAIN).wants_unload(chunk_x(1), 2));
    assert!(
        saves.of_mut(RealmId::MAIN).wants_unload(chunk_x(0), 2),
        "already waiting: still waits"
    );
    assert!(
        !saves.of_mut(RealmId::MAIN).wants_unload(chunk_x(2), 2),
        "past the cap: released"
    );
    assert!(!saves.of(RealmId::MAIN).needs_first_save(chunk_x(2)));
    assert_eq!(saves.first_saves_dropped(), 1);
    assert!(
        !saves.of_mut(RealmId::MAIN).wants_unload(chunk_x(7), 2),
        "never explored: nothing to wait for"
    );
    assert_eq!(saves.first_saves_dropped(), 1);
}

/// While more than one commit is unanswered, a tick sends its journal rows and due
/// checkpoints only: optional work never delays the journal edits wait for.
#[test]
fn optional_checkpoints_wait_while_the_writer_is_behind() {
    let messages = messages_of(0..2);
    let mut saves = ChunkSaves::default();
    saves.of_mut(RealmId::MAIN).mark_explored(chunk_x(1));
    saves.of_mut(RealmId::MAIN).record(
        [record(chunk_x(0).block(LocalPos::new(0, 0, 0).unwrap()), 1)],
        DEFAULT_CHECKPOINT_EDITS,
        Tick(0),
    );
    saves.confirmations.sent(RequestId(1), Vec::new());
    saves.confirmations.sent(RequestId(2), Vec::new());
    let batch = saves
        .take_batch(&messages, scheduler(8, usize::MAX, 0))
        .unwrap();
    assert_eq!(batch.edits.len(), 1);
    assert_eq!(checkpointed(&batch), [chunk_x(0)], "the due one only");
    assert!(saves.of(RealmId::MAIN).needs_first_save(chunk_x(1)));
    assert!(saves.confirmations.answered(RequestId(1)).is_some());
    let batch = saves
        .take_batch(&messages, scheduler(8, usize::MAX, 0))
        .unwrap();
    assert_eq!(
        checkpointed(&batch),
        [chunk_x(1)],
        "one in flight: caught up"
    );
}

/// The scheduler's indexes (longest and oldest journals first) follow the journals: rows read
/// back and recorded, a checkpoint and an unload.
#[test]
fn the_scheduler_indexes_follow_the_journals() {
    let mut saves = ChunkSaves::default();
    saves.of_mut(RealmId::MAIN).mark_on_disk(chunk_x(0), 3);
    saves.of_mut(RealmId::MAIN).mark_on_disk(chunk_x(1), 0);
    let cell = chunk_x(1).block(LocalPos::new(0, 0, 0).unwrap());
    for revision in 1..=2 {
        saves.of_mut(RealmId::MAIN).record(
            [record(cell, revision)],
            DEFAULT_CHECKPOINT_EDITS,
            Tick(5),
        );
    }
    let by_rows: Vec<(usize, RealmChunk)> = saves.journal.longest_first().collect();
    assert_eq!(
        by_rows,
        [(3, in_main(chunk_x(0))), (2, in_main(chunk_x(1)))]
    );
    let ages: Vec<RealmChunk> = saves.journal.dirty_order().collect();
    assert_eq!(
        ages,
        [in_main(chunk_x(0)), in_main(chunk_x(1))],
        "in the order they became dirty"
    );
    assert_eq!(saves.journal.total(), 5);
    saves.of_mut(RealmId::MAIN).forget(chunk_x(0));
    saves.checkpointed(in_main(chunk_x(1)));
    assert!(
        saves.journal.longest_first().next().is_none()
            && saves.journal.dirty_order().next().is_none()
    );
    assert_eq!(saves.journal.dirty_len(), 0);
    assert_eq!(saves.journal.total(), 0);
}

/// Edits of a tick that go from one chunk to another and back count as they do one by one: the same
/// rows, the same order, the same checkpoints due.
#[test]
fn edits_recorded_together_count_as_they_do_one_by_one() {
    const CHECKPOINT_EDITS: usize = 5;
    let known = || {
        let mut saves = ChunkSaves::default();
        // After the edits below, one row short of a checkpoint, and exactly at one.
        saves.of_mut(RealmId::MAIN).mark_on_disk(chunk_x(0), 1);
        saves.of_mut(RealmId::MAIN).mark_on_disk(chunk_x(1), 3);
        saves
    };
    let cell = |chunk: i32| chunk_x(chunk).block(LocalPos::default());
    // Chunk 2 has nothing on disk: due at its first edit.
    let edits: Vec<_> = [(0, 1), (0, 2), (1, 1), (1, 2), (0, 3), (2, 1)]
        .map(|(chunk, revision)| record(cell(chunk), revision))
        .into();

    let mut together = known();
    together
        .of_mut(RealmId::MAIN)
        .record(edits.iter().copied(), CHECKPOINT_EDITS, Tick(5));
    let mut alone = known();
    for &edit in &edits {
        alone
            .of_mut(RealmId::MAIN)
            .record([edit], CHECKPOINT_EDITS, Tick(5));
    }

    let rows = |saves: &ChunkSaves| saves.journal.longest_first().collect::<Vec<_>>();
    assert_eq!(
        rows(&together),
        [(5, 1), (4, 0), (1, 2)].map(|(rows, x)| (rows, in_main(chunk_x(x))))
    );
    assert_eq!(rows(&together), rows(&alone));
    assert_eq!(together.journal.total(), 10);
    assert!(
        together
            .journal
            .dirty_order()
            .eq(alone.journal.dirty_order())
    );
    let due: Vec<RealmChunk> = together.due.iter().copied().collect();
    assert_eq!(due, [in_main(chunk_x(1)), in_main(chunk_x(2))]);
    assert_eq!(together.due, alone.due);
    assert_eq!(together.rows.edits.len(), edits.len());
}

/// A chunk on disk edited this tick without a due checkpoint, and given one by the age rule
/// in the same tick: the real writer accepts the batch (its journal row and the checkpoint
/// at that row's revision), and the chunk reads back at that revision with no journal left.
#[test]
fn an_optional_checkpoint_rides_with_its_chunks_edit_of_the_tick() {
    let temp = TempDir::new("saves", "optional");
    let WorldDb {
        client,
        loads,
        writer,
        ..
    } = WorldDb::open(&temp.db(), DbSettings::default()).unwrap();
    let pos = ChunkPos::new(-1, 0, 3);
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_plugins(plugin)
        .add_plugins(crate::opening::plugin)
        .insert_resource(WorldDatabase(client))
        .insert_resource(WorldLimits {
            checkpoint_age_ticks: 1,
            ..WorldLimits::default()
        })
        .insert_resource(Tick(0))
        .init_main::<RealmBlocks>()
        .init_main::<StaleChunks>()
        .insert_main(messages_with(pos, 1, 4));
    let cell = pos.block(LocalPos::new(3, 1, 1).unwrap());
    let other = pos.block(LocalPos::new(4, 1, 1).unwrap());

    // Tick 0: the first edit, with the due checkpoint.
    app.world_mut()
        .resource_mut::<ChunkSaves>()
        .of_mut(RealmId::MAIN)
        .record([record(cell, 1)], DEFAULT_CHECKPOINT_EDITS, Tick(0));
    app.update();
    wait_until(WAIT, || {
        app.update();
        !app.world()
            .resource::<ChunkSaves>()
            .of(RealmId::MAIN)
            .is_unconfirmed(pos)
    });
    // Tick 1: an edit to revision 2, not due; its journal is a tick old, so the age rule
    // adds the chunk's checkpoint to the same batch.
    app.insert_resource(Tick(1))
        .insert_main(messages_with(pos, 2, 4));
    app.world_mut()
        .resource_mut::<ChunkSaves>()
        .of_mut(RealmId::MAIN)
        .record([record(other, 2)], DEFAULT_CHECKPOINT_EDITS, Tick(0));
    app.update();
    assert_eq!(
        app.world()
            .resource::<ChunkSaves>()
            .of(RealmId::MAIN)
            .journal_rows(pos),
        0,
        "the scheduler checkpointed it"
    );
    wait_until(WAIT, || {
        app.update();
        app.world()
            .resource::<ChunkSaves>()
            .confirmations
            .in_flight()
            == 0
    });
    let saves = app.world().resource::<ChunkSaves>();
    assert!(saves.accepts_edits(), "the writer took the batch");
    assert!(!saves.of(RealmId::MAIN).is_unconfirmed(pos));
    let StoredChunk {
        revision, edits, ..
    } = loads
        .load_blocking(ChunkKey::main(pos).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(revision, ChunkRevision(2));
    assert!(edits.is_empty(), "{edits:?}");
    drop(app);
    writer.shutdown().unwrap();
}

/// The unload class is a round robin: with more chunks waiting than the budget, the next
/// tick goes on after the last one served, not back to the smallest position.
#[test]
fn the_unload_class_serves_its_chunks_in_turn() {
    let messages = messages_of(0..4);
    let mut saves = ChunkSaves::default();
    for x in 0..4 {
        saves.of_mut(RealmId::MAIN).mark_explored(chunk_x(x));
        assert!(
            saves
                .of_mut(RealmId::MAIN)
                .wants_unload(chunk_x(x), usize::MAX)
        );
    }
    let batch = saves
        .take_batch(&messages, scheduler(2, usize::MAX, 0))
        .unwrap();
    assert_eq!(checkpointed(&batch), [chunk_x(0), chunk_x(1)]);
    // A newcomer below the cursor waits for its turn.
    saves.of_mut(RealmId::MAIN).mark_explored(chunk_x(-1));
    assert!(
        saves
            .of_mut(RealmId::MAIN)
            .wants_unload(chunk_x(-1), usize::MAX)
    );
    let batch = saves
        .take_batch(&messages_of(-1..4), scheduler(2, usize::MAX, 0))
        .unwrap();
    assert_eq!(checkpointed(&batch), [chunk_x(2), chunk_x(3)]);
}

/// A chunk wanted again leaves the unload class and frees its place under the cap; it keeps
/// its first save.
#[test]
fn a_chunk_wanted_again_leaves_the_unload_class() {
    let mut saves = ChunkSaves::default();
    saves.of_mut(RealmId::MAIN).mark_explored(chunk_x(0));
    saves.of_mut(RealmId::MAIN).mark_explored(chunk_x(1));
    assert!(saves.of_mut(RealmId::MAIN).wants_unload(chunk_x(0), 1));
    assert!(
        !saves.of_mut(RealmId::MAIN).wants_unload(chunk_x(1), 1),
        "the cap is reached"
    );
    saves.of_mut(RealmId::MAIN).cancel_unload_wait(chunk_x(0));
    assert_eq!(saves.first_saves.waiting_len(), 0);
    assert!(
        saves.of(RealmId::MAIN).needs_first_save(chunk_x(0)),
        "its first save stays"
    );
    saves.of_mut(RealmId::MAIN).mark_explored(chunk_x(2));
    assert!(
        saves.of_mut(RealmId::MAIN).wants_unload(chunk_x(2), 1),
        "its place is free again"
    );
}

/// Without a world database, nothing is kept: the journal index is cleared whole with the
/// rest, so its parts stay in step.
#[test]
fn without_a_database_the_journal_index_is_cleared_whole() {
    let mut saves = ChunkSaves::default();
    saves.of_mut(RealmId::MAIN).mark_on_disk(chunk_x(0), 0);
    saves.of_mut(RealmId::MAIN).record(
        [record(chunk_x(0).block(LocalPos::default()), 1)],
        1_000,
        Tick(0),
    );
    assert_eq!(saves.of(RealmId::MAIN).journal_rows(chunk_x(0)), 1);
    saves.discard();
    assert_eq!(saves.of(RealmId::MAIN).journal_rows(chunk_x(0)), 0);
    assert_eq!(saves.journal.total(), 0);
    assert!(
        saves.journal.longest_first().next().is_none()
            && saves.journal.dirty_order().next().is_none()
    );
}
