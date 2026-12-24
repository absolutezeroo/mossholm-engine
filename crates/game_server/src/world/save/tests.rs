//! Chunk saves, tick side: the first checkpoint goes with the first edit, the unconfirmed map
//! covers journal rows and a carried batch and is cleared by the exact request only, a full
//! queue keeps the batch and refuses edits, a failure halts; the checkpoint scheduler's
//! classes, budget and rules; and a headless app saving to a real world database, read back.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use game_persistence::{
    ChunkKey, DbError, DbSettings, Outcome, Reply, RequestId, SavedChunk, StoredChunk, StoredTimed,
    WorldDb,
};
use game_protocol::{ChunkPayload, WorldToClient};
use game_voxel::{BlockId, BlockPos, ChunkPos, ChunkRevision, ChunkStorage, LocalPos};

use super::*;
use crate::test_support::{TempDir, WriteLock, uniform_checkpoint, wait_until};

/// How long a test waits for the writer.
const WAIT: Duration = Duration::from_secs(10);

fn messages_with(pos: ChunkPos, revision: u32, block: u16) -> ChunkMessages {
    ChunkMessages(BTreeMap::from([(
        pos,
        WorldToClient::ChunkData {
            pos,
            revision: ChunkRevision(revision),
            payload: ChunkPayload::Uniform(BlockId(block)),
            parts: None,
            sky: game_protocol::SkyMask::Open,
            fluids: None,
        },
    )]))
}

/// The scheduler adds nothing: only the due checkpoints.
const DUE_ONLY: SaveSchedule = SaveSchedule {
    budget: 0,
    age_ticks: u32::MAX,
    max_journal_rows: usize::MAX,
    now: Tick(0),
    clock: None,
};

/// Uniform chunks `(x, 0, 0)` for each `x` of `xs`, at revision 1.
fn messages_of(xs: impl IntoIterator<Item = i32>) -> ChunkMessages {
    ChunkMessages(
        xs.into_iter()
            .flat_map(|x| messages_with(ChunkPos::new(x, 0, 0), 1, 0).0)
            .collect(),
    )
}

/// The chunks of `batch`'s checkpoints, in order.
fn checkpointed(batch: &TickBatch) -> Vec<ChunkPos> {
    batch
        .checkpoints
        .iter()
        .map(|checkpoint| checkpoint.chunk.pos())
        .collect()
}

fn chunk_x(x: i32) -> ChunkPos {
    ChunkPos::new(x, 0, 0)
}

fn record(pos: BlockPos, revision: u32) -> EditRecord {
    EditRecord {
        pos,
        revision: ChunkRevision(revision),
        block: BlockId::AIR,
        second: game_voxel::BlockId::AIR,
        fluid: game_voxel::BlockId::AIR,
    }
}

fn committed(id: u64, saved: &[(ChunkPos, u32)]) -> Reply {
    Reply {
        id: RequestId(id),
        result: Ok(Outcome::TickCommitted(
            saved
                .iter()
                .map(|&(pos, revision)| SavedChunk {
                    chunk: ChunkKey::of(pos).unwrap(),
                    revision: ChunkRevision(revision),
                })
                .collect(),
        )),
    }
}

#[test]
fn the_first_edit_of_a_chunk_carries_its_checkpoint_and_later_ones_do_not() {
    let pos = ChunkPos::new(0, 0, 0);
    let mut saves = ChunkSaves::default();
    saves.record(
        [record(BlockPos::new(1, 2, 3), 1)],
        DEFAULT_CHECKPOINT_EDITS,
        Tick(0),
    );
    let batch = saves
        .take_batch(&messages_with(pos, 1, 0), DUE_ONLY)
        .unwrap();
    assert_eq!(batch.edits.len(), 1);
    assert_eq!(batch.checkpoints.len(), 1);
    assert_eq!(batch.checkpoints[0].revision, ChunkRevision(1));
    assert_eq!(
        saves.confirmations.entry(pos),
        Some(None),
        "recorded, not sent"
    );

    saves.record(
        [record(BlockPos::new(1, 2, 4), 2)],
        DEFAULT_CHECKPOINT_EDITS,
        Tick(0),
    );
    let batch = saves
        .take_batch(&messages_with(pos, 2, 0), DUE_ONLY)
        .unwrap();
    assert_eq!(batch.edits.len(), 1);
    assert!(batch.checkpoints.is_empty(), "already on disk (queued)");
    // Nothing recorded: nothing to send.
    assert!(
        saves
            .take_batch(&messages_with(pos, 2, 0), DUE_ONLY)
            .is_none()
    );
}

/// Fix of the S4b-5c review: a chunk loaded from disk got no checkpoint ever again, so its
/// journal grew across sessions until the loader quarantined it (and, in the spawn area, the
/// server could not start). Its journal rows read back at load count towards the threshold.
#[test]
fn a_loaded_chunks_journal_gets_a_checkpoint_at_the_threshold() {
    let pos = ChunkPos::new(0, 0, 0);
    let mut saves = ChunkSaves::default();
    // Loaded with 2 rows after its checkpoint; threshold 4.
    saves.mark_on_disk(pos, 2);
    saves.record([record(BlockPos::new(0, 0, 0), 11)], 4, Tick(0));
    let batch = saves
        .take_batch(&messages_with(pos, 11, 0), DUE_ONLY)
        .unwrap();
    assert!(batch.checkpoints.is_empty(), "3 rows: below the threshold");
    saves.record([record(BlockPos::new(0, 0, 1), 12)], 4, Tick(0));
    let batch = saves
        .take_batch(&messages_with(pos, 12, 0), DUE_ONLY)
        .unwrap();
    assert_eq!(
        batch.checkpoints.len(),
        1,
        "the 4th row carries a checkpoint"
    );
    assert_eq!(batch.checkpoints[0].revision, ChunkRevision(12));
    // The checkpoint deleted the rows: counting starts again.
    for (i, revision) in (13..16).enumerate() {
        let cell = BlockPos::new(0, 1, i as i32);
        saves.record([record(cell, revision)], 4, Tick(0));
        let batch = saves
            .take_batch(&messages_with(pos, revision, 0), DUE_ONLY)
            .unwrap();
        assert!(
            batch.checkpoints.is_empty(),
            "row {} after the checkpoint",
            i + 1
        );
    }
    saves.record([record(BlockPos::new(0, 2, 0), 16)], 4, Tick(0));
    let batch = saves
        .take_batch(&messages_with(pos, 16, 0), DUE_ONLY)
        .unwrap();
    assert_eq!(batch.checkpoints.len(), 1);
}

/// However many edits a chunk gets, its journal never holds more than the threshold's rows:
/// far below the loader's `MAX_JOURNAL_ROWS`.
#[test]
fn a_chunks_journal_stays_bounded_whatever_the_edits() {
    let pos = ChunkPos::new(0, 0, 0);
    let mut saves = ChunkSaves::default();
    saves.mark_on_disk(pos, 0);
    let mut since = 0_usize;
    for revision in 1..=1_000_u32 {
        saves.record([record(BlockPos::new(0, 0, 0), revision)], 8, Tick(0));
        let batch = saves
            .take_batch(&messages_with(pos, revision, 0), DUE_ONLY)
            .unwrap();
        since = if batch.checkpoints.is_empty() {
            since + 1
        } else {
            0
        };
        assert!(since < 8, "{since} rows on disk after the checkpoint");
    }
}

/// An unloaded chunk is forgotten: its next edit (after it was loaded again and marked) or,
/// if it never was, its first edit carries a checkpoint, which is always safe.
#[test]
fn a_forgotten_chunk_gets_a_checkpoint_with_its_next_edit() {
    let pos = ChunkPos::new(0, 0, 0);
    let mut saves = ChunkSaves::default();
    saves.mark_on_disk(pos, 3);
    saves.forget(pos);
    assert!(saves.on_disk.is_empty() && saves.journal.known_len() == 0);
    saves.record(
        [record(BlockPos::new(0, 0, 0), 4)],
        DEFAULT_CHECKPOINT_EDITS,
        Tick(0),
    );
    let batch = saves
        .take_batch(&messages_with(pos, 4, 0), DUE_ONLY)
        .unwrap();
    assert_eq!(batch.checkpoints.len(), 1);
}

/// A journal row alone (no checkpoint) leaves its chunk unconfirmed: unloading it, then
/// loading it back before the writer commits, would lose the edit.
#[test]
fn a_journal_row_alone_makes_its_chunk_unconfirmed() {
    let pos = ChunkPos::new(0, 0, 0);
    let mut saves = ChunkSaves::default();
    saves.mark_on_disk(pos, 0);
    assert!(!saves.is_unconfirmed(pos));
    saves.record(
        [record(BlockPos::new(0, 0, 0), 1)],
        DEFAULT_CHECKPOINT_EDITS,
        Tick(0),
    );
    let batch = saves
        .take_batch(&messages_with(pos, 1, 0), DUE_ONLY)
        .unwrap();
    assert!(batch.checkpoints.is_empty(), "on disk: a row only");
    assert!(saves.is_unconfirmed(pos));
}

/// Only the confirmation of the request carrying a chunk's latest save clears it: an older
/// request's confirmation (the writer is FIFO, it always comes first) leaves it unconfirmed.
#[test]
fn only_the_confirmation_of_the_last_request_clears_an_unconfirmed_chunk() {
    let (pos, other) = (chunk_x(0), chunk_x(1));
    let mut saves = ChunkSaves::default();
    saves.confirmations.sent(RequestId(1), vec![pos, other]);
    saves.confirmations.sent(RequestId(2), vec![pos]);
    assert!(saves.on_reply(&committed(1, &[])));
    assert!(
        saves.is_unconfirmed(pos),
        "a later request carries its save"
    );
    assert!(!saves.is_unconfirmed(other));
    assert!(saves.on_reply(&committed(2, &[])));
    assert!(!saves.is_unconfirmed(pos));
    // A reply that is not a commit of this resource is left to others.
    assert!(!saves.on_reply(&committed(3, &[])));
    assert!(saves.accepts_edits());
}

/// A failed commit leaves its chunks unconfirmed for good: never unloaded, never loaded over.
#[test]
fn a_failed_commit_leaves_its_chunks_unconfirmed() {
    let pos = chunk_x(0);
    let mut saves = ChunkSaves::default();
    saves.confirmations.sent(RequestId(4), vec![pos]);
    saves.mark_explored(chunk_x(1));
    assert!(saves.on_reply(&Reply {
        id: RequestId(4),
        result: Err(DbError::JournalHalted),
    }));
    assert!(saves.halted());
    assert!(saves.is_unconfirmed(pos));
    // Nothing more can be saved: an explored chunk is released (generated again identical).
    assert!(!saves.needs_first_save(chunk_x(1)));
    saves.mark_explored(chunk_x(2));
    assert!(!saves.needs_first_save(chunk_x(2)));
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
        saves.record(
            [record(BlockPos::new(0, 0, 0), 1)],
            DEFAULT_CHECKPOINT_EDITS,
            Tick(0),
        );
        assert!(!saves.has_unsent());
    }
}

/// A headless app that journals two ticks of edits of one chunk to a real world database;
/// read back, the chunk is its first checkpoint (with the first tick's two edits, at the
/// last one's revision) and the second tick's journal row.
#[test]
fn edits_reach_the_world_database_as_a_checkpoint_and_its_journal() {
    let temp = TempDir::new("saves", "app");
    let WorldDb {
        client,
        loads,
        writer,
        ..
    } = WorldDb::open(&temp.db(), DbSettings::default()).unwrap();
    let pos = ChunkPos::new(2, 0, -1);
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_plugins(plugin)
        .add_plugins(crate::world::database::plugin)
        .init_resource::<WorldLimits>()
        .init_resource::<Tick>()
        .init_resource::<VoxelWorld>()
        .init_resource::<StaleChunks>()
        .insert_resource(WorldDatabase(client))
        .insert_resource(messages_with(pos, 1, 4));
    let cell = pos.block(LocalPos::new(1, 1, 1).unwrap());
    let other = pos.block(LocalPos::new(2, 1, 1).unwrap());

    // Tick 1: two edits of the never-saved chunk, to revisions 1 and 2 (the cached chunk is
    // at revision 2 after them): the checkpoint must be at the last one's revision.
    app.insert_resource(messages_with(pos, 2, 4));
    app.world_mut().resource_mut::<ChunkSaves>().record(
        [record(cell, 1), record(cell, 2)],
        DEFAULT_CHECKPOINT_EDITS,
        Tick(0),
    );
    app.update();
    wait_until(WAIT, || {
        app.update();
        !app.world().resource::<ChunkSaves>().is_unconfirmed(pos)
    });
    // Tick 2: an edit to revision 3, a journal row only.
    app.insert_resource(messages_with(pos, 3, 4));
    app.world_mut().resource_mut::<ChunkSaves>().record(
        [record(other, 3)],
        DEFAULT_CHECKPOINT_EDITS,
        Tick(0),
    );
    app.update();
    // Sent in this update's `PostUpdate`; its reply is drained in a later update's `First`.
    assert!(app.world().resource::<ChunkSaves>().is_unconfirmed(pos));
    wait_until(WAIT, || {
        app.update();
        app.world()
            .resource::<ChunkSaves>()
            .confirmations
            .in_flight()
            == 0
    });
    let saves = app.world().resource::<ChunkSaves>();
    assert!(saves.accepts_edits());
    assert!(!saves.is_unconfirmed(pos), "the journal row is confirmed");

    let StoredChunk {
        revision,
        blob,
        parts,
        fluids,
        timed,
        edits,
    } = loads
        .load_blocking(ChunkKey::of(pos).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(revision, ChunkRevision(2));
    assert!(parts.is_none() && fluids.is_none());
    assert_eq!(timed, StoredTimed::default());
    assert_eq!(blob.decode().unwrap(), ChunkStorage::Uniform(BlockId(4)));
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].revision, ChunkRevision(3));
    assert_eq!(edits[0].local, other.split().1);
    drop(app);
    writer.shutdown().unwrap();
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
        saves.record(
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
        saves.confirmations.entry(chunk_x(0)),
        Some(Some(_))
    ));
    assert!(saves.is_unconfirmed(chunk_x(1)));
    assert_eq!(
        saves.confirmations.entry(chunk_x(2)),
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
    assert!(saves.is_unconfirmed(chunk_x(2)));
    wait_until(WAIT, || {
        while let Some(reply) = client.try_recv().unwrap() {
            assert!(saves.on_reply(&reply), "{reply:?}");
        }
        saves.confirmations.in_flight() == 0
    });
    assert!(!saves.halted());
    assert!((0..3).all(|x| !saves.is_unconfirmed(chunk_x(x))));
    writer.shutdown().unwrap();
}

/// An applied edit outside the saved world cannot be journaled: the saves halt, so its
/// chunk is never unloaded with the edit in memory only.
#[test]
fn an_edit_outside_the_saved_world_halts_the_saves() {
    let mut saves = ChunkSaves::default();
    saves.record(
        [record(BlockPos::new(i32::MAX, 0, 0), 1)],
        DEFAULT_CHECKPOINT_EDITS,
        Tick(0),
    );
    assert!(saves.halted());
    assert!(!saves.accepts_edits());
    assert_eq!(saves.queued_edits(), 0);
}

/// Step M5: a mixed cell's change is journaled with its second part (in M4, before the
/// journal carried one, the saves halted instead).
#[test]
fn a_mixed_cell_is_journaled_with_its_second_part() {
    let mut saves = ChunkSaves::default();
    saves.record(
        [EditRecord {
            second: BlockId(7),
            ..record(BlockPos::new(0, 0, 0), 1)
        }],
        DEFAULT_CHECKPOINT_EDITS,
        Tick(0),
    );
    assert!(!saves.halted());
    assert_eq!(
        saves
            .edits
            .iter()
            .map(|edit| edit.second)
            .collect::<Vec<_>>(),
        [BlockId(7)]
    );
}

/// A checkpoint holds the chunk as the tick leaves it, encoded for it if the chunk changed. The
/// due ones are all made at once (their first edits ride the same transaction); the ones that
/// can wait share the tick's encodings, the rest go with the next ticks.
#[test]
fn a_checkpoint_carries_what_the_chunk_became() {
    use crate::world::MAX_ENCODES_PER_TICK;

    let count = i32::try_from(MAX_ENCODES_PER_TICK).unwrap() + 4;
    let changed = || {
        let mut world = VoxelWorld::default();
        let mut stale = StaleChunks::default();
        for x in 0..count {
            world.insert_chunk(chunk_x(x), ChunkStorage::Uniform(BlockId(7)));
            stale.mark(chunk_x(x));
        }
        // The cache still holds what they were: air.
        (world, stale, messages_of(0..count))
    };
    let became_7 = |batch: &TickBatch| {
        batch
            .checkpoints
            .iter()
            .all(|c| c.blob.decode().unwrap() == ChunkStorage::Uniform(BlockId(7)))
    };

    // Each chunk's first edit: its checkpoint is due.
    let (world, mut stale, mut messages) = changed();
    let mut saves = ChunkSaves::default();
    saves.record(
        (0..count).map(|x| record(chunk_x(x).block(LocalPos::default()), 1)),
        DEFAULT_CHECKPOINT_EDITS,
        Tick(0),
    );
    let bytes = CurrentBytes::new(&mut messages, &mut stale, &world);
    let batch = saves.take_batch(bytes, DUE_ONLY).unwrap();
    assert_eq!(
        checkpointed(&batch),
        (0..count).map(chunk_x).collect::<Vec<_>>()
    );
    assert!(became_7(&batch), "the bytes of before the edit");

    // Explored chunks: their first saves can wait.
    let (world, mut stale, mut messages) = changed();
    let mut saves = ChunkSaves::default();
    for x in 0..count {
        saves.mark_explored(chunk_x(x));
    }
    let mut saved = BTreeSet::new();
    for expected in [MAX_ENCODES_PER_TICK, 4] {
        let bytes = CurrentBytes::new(&mut messages, &mut stale, &world);
        let batch = saves
            .take_batch(bytes, scheduler(64, usize::MAX, 0))
            .unwrap();
        assert_eq!(batch.checkpoints.len(), expected);
        assert!(became_7(&batch));
        saved.extend(checkpointed(&batch));
    }
    assert_eq!(saved, (0..count).map(chunk_x).collect::<BTreeSet<_>>());
}

#[test]
fn an_edited_chunk_without_bytes_halts_the_saves() {
    let mut saves = ChunkSaves::default();
    saves.mark_explored(chunk_x(5));
    saves.record(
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
        !saves.needs_first_save(chunk_x(5)),
        "a halt releases the first saves: nothing holds the chunk in memory"
    );
}

/// `chunk_checkpoint_age_ticks` in the scheduler tests.
const AGE: u32 = 100;

fn scheduler(budget: usize, max_journal_rows: usize, now: u32) -> SaveSchedule {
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
    saves.mark_on_disk(chunk_x(3), 5);
    // 2: the longest journal (also old).
    saves.mark_on_disk(chunk_x(2), 50);
    // 1: explored, and the unload sweep waits for it.
    saves.mark_explored(chunk_x(1));
    assert!(saves.wants_unload(chunk_x(1), usize::MAX));
    // 4 and 5: explored.
    saves.mark_explored(chunk_x(4));
    saves.mark_explored(chunk_x(5));
    // 0: explored, then edited: its first edit makes its checkpoint due.
    saves.mark_explored(chunk_x(0));
    saves.record(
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
    assert!(saves.needs_first_save(chunk_x(4)) && saves.needs_first_save(chunk_x(5)));
    assert_eq!(saves.first_saves.waiting_len(), 0);
    // Every checkpointed chunk waits for this batch's request.
    assert!((0..4).all(|x| saves.confirmations.entry(chunk_x(x)) == Some(None)));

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
        saves.mark_on_disk(chunk_x(x), 10 + x as usize);
    }
    // Every chunk edited at the threshold: all due, all long, all old.
    let edits: Vec<EditRecord> = (0..40)
        .map(|x| record(chunk_x(x).block(LocalPos::new(0, 0, 0).unwrap()), 1))
        .collect();
    saves.record(edits, 1, Tick(AGE + 1));
    for x in 40..60 {
        saves.mark_explored(chunk_x(x));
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
    saves.mark_explored(chunk_x(0));
    saves.mark_explored(chunk_x(1));
    assert!(saves.wants_unload(chunk_x(1), usize::MAX));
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
    assert!(saves.needs_first_save(chunk_x(0)) && saves.needs_first_save(chunk_x(1)));
    let batch = saves
        .take_batch(&messages, scheduler(8, usize::MAX, 0))
        .unwrap();
    assert_eq!(
        checkpointed(&batch),
        [chunk_x(1), chunk_x(0)],
        "the waited one first"
    );
    assert!(!saves.needs_first_save(chunk_x(0)) && !saves.needs_first_save(chunk_x(1)));
}

/// Past `max_journal_rows`, the chunks with the most rows get checkpoints first, until the
/// total is back under the cap.
#[test]
fn past_the_global_cap_the_longest_journals_go_first() {
    let messages = messages_of(0..3);
    let mut saves = ChunkSaves::default();
    saves.mark_on_disk(chunk_x(0), 200);
    saves.mark_on_disk(chunk_x(1), 600);
    saves.mark_on_disk(chunk_x(2), 300);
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
        saves.mark_on_disk(chunk_x(x), 0);
    }
    let start = u32::MAX - 5;
    let edits: Vec<EditRecord> = (0..3)
        .map(|x| record(chunk_x(x).block(LocalPos::new(0, 0, 0).unwrap()), 1))
        .collect();
    saves.record(edits, DEFAULT_CHECKPOINT_EDITS, Tick(start));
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
    saves.mark_on_disk(chunk_x(0), 7);
    saves.mark_explored(chunk_x(1));
    assert!(saves.wants_unload(chunk_x(1), usize::MAX));
    assert_eq!(saves.journal.total(), 7);
    saves.forget(chunk_x(0));
    saves.forget(chunk_x(1));
    assert_eq!(saves.journal.total(), 0);
    assert!(saves.journal.dirty_len() == 0 && saves.first_saves.waiting_len() == 0);
    assert!(!saves.needs_first_save(chunk_x(1)));
    assert!(
        saves
            .take_batch(&messages, scheduler(8, MIN_JOURNAL_ROWS, AGE * 2))
            .is_none()
    );
    // Explored, then gone from the cache without a `forget`: dropped when met.
    saves.mark_explored(chunk_x(9));
    assert!(
        saves
            .take_batch(&messages, scheduler(8, MIN_JOURNAL_ROWS, 0))
            .is_none()
    );
    assert!(!saves.needs_first_save(chunk_x(9)));
}

/// A chunk only waiting for its confirmation needs nothing from the scheduler: the unload
/// sweep's wish is recorded only for a chunk that still needs its first save.
#[test]
fn only_a_chunk_needing_its_first_save_waits_in_the_unload_class() {
    let mut saves = ChunkSaves::default();
    saves.confirmations.sent(RequestId(1), vec![chunk_x(0)]);
    assert!(
        !saves.wants_unload(chunk_x(0), usize::MAX),
        "no first save to wait for (the sweep checks `is_unconfirmed` itself)"
    );
    assert_eq!(saves.first_saves.waiting_len(), 0);
    saves.mark_explored(chunk_x(1));
    assert!(saves.wants_unload(chunk_x(1), usize::MAX));
    assert!(saves.first_saves.is_waiting(chunk_x(1)));
}

/// Past `max_unload_waits` chunks held for their first save, an explored chunk the unload
/// sweep wants is released (counted) and unloads unsaved; one already waiting keeps waiting.
#[test]
fn explored_chunks_past_the_wait_cap_unload_unsaved() {
    let mut saves = ChunkSaves::default();
    for x in 0..3 {
        saves.mark_explored(chunk_x(x));
    }
    assert!(saves.wants_unload(chunk_x(0), 2));
    assert!(saves.wants_unload(chunk_x(1), 2));
    assert!(
        saves.wants_unload(chunk_x(0), 2),
        "already waiting: still waits"
    );
    assert!(!saves.wants_unload(chunk_x(2), 2), "past the cap: released");
    assert!(!saves.needs_first_save(chunk_x(2)));
    assert_eq!(saves.first_saves_dropped(), 1);
    assert!(
        !saves.wants_unload(chunk_x(7), 2),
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
    saves.mark_explored(chunk_x(1));
    saves.record(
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
    assert!(saves.needs_first_save(chunk_x(1)));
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
    saves.mark_on_disk(chunk_x(0), 3);
    saves.mark_on_disk(chunk_x(1), 0);
    let cell = chunk_x(1).block(LocalPos::new(0, 0, 0).unwrap());
    for revision in 1..=2 {
        saves.record([record(cell, revision)], DEFAULT_CHECKPOINT_EDITS, Tick(5));
    }
    let by_rows: Vec<(usize, ChunkPos)> = saves.journal.longest_first().collect();
    assert_eq!(by_rows, [(3, chunk_x(0)), (2, chunk_x(1))]);
    let ages: Vec<ChunkPos> = saves.journal.dirty_order().collect();
    assert_eq!(
        ages,
        [chunk_x(0), chunk_x(1)],
        "in the order they became dirty"
    );
    assert_eq!(saves.journal.total(), 5);
    saves.forget(chunk_x(0));
    saves.checkpointed(chunk_x(1));
    assert!(
        saves.journal.longest_first().next().is_none()
            && saves.journal.dirty_order().next().is_none()
    );
    assert_eq!(saves.journal.dirty_len(), 0);
    assert_eq!(saves.journal.total(), 0);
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
        .add_plugins(crate::world::database::plugin)
        .insert_resource(WorldDatabase(client))
        .insert_resource(WorldLimits {
            checkpoint_age_ticks: 1,
            ..WorldLimits::default()
        })
        .insert_resource(Tick(0))
        .init_resource::<VoxelWorld>()
        .init_resource::<StaleChunks>()
        .insert_resource(messages_with(pos, 1, 4));
    let cell = pos.block(LocalPos::new(3, 1, 1).unwrap());
    let other = pos.block(LocalPos::new(4, 1, 1).unwrap());

    // Tick 0: the first edit, with the due checkpoint.
    app.world_mut().resource_mut::<ChunkSaves>().record(
        [record(cell, 1)],
        DEFAULT_CHECKPOINT_EDITS,
        Tick(0),
    );
    app.update();
    wait_until(WAIT, || {
        app.update();
        !app.world().resource::<ChunkSaves>().is_unconfirmed(pos)
    });
    // Tick 1: an edit to revision 2, not due; its journal is a tick old, so the age rule
    // adds the chunk's checkpoint to the same batch.
    app.insert_resource(Tick(1))
        .insert_resource(messages_with(pos, 2, 4));
    app.world_mut().resource_mut::<ChunkSaves>().record(
        [record(other, 2)],
        DEFAULT_CHECKPOINT_EDITS,
        Tick(0),
    );
    app.update();
    assert_eq!(
        app.world().resource::<ChunkSaves>().journal_rows(pos),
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
    assert!(!saves.is_unconfirmed(pos));
    let StoredChunk {
        revision, edits, ..
    } = loads
        .load_blocking(ChunkKey::of(pos).unwrap())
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
        saves.mark_explored(chunk_x(x));
        assert!(saves.wants_unload(chunk_x(x), usize::MAX));
    }
    let batch = saves
        .take_batch(&messages, scheduler(2, usize::MAX, 0))
        .unwrap();
    assert_eq!(checkpointed(&batch), [chunk_x(0), chunk_x(1)]);
    // A newcomer below the cursor waits for its turn.
    saves.mark_explored(chunk_x(-1));
    assert!(saves.wants_unload(chunk_x(-1), usize::MAX));
    let batch = saves
        .take_batch(&messages_of(-1..4), scheduler(2, usize::MAX, 0))
        .unwrap();
    assert_eq!(checkpointed(&batch), [chunk_x(2), chunk_x(3)]);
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
    saves.record(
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

/// Failed before (audit A51): when the deadline of the final save passed with a batch the full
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
    saves.record(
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
        .init_resource::<VoxelWorld>()
        .init_resource::<StaleChunks>()
        .insert_resource(messages_of([1]))
        .insert_resource(saves);
    let report = crate::shutdown::final_save(&mut app, Instant::now());
    assert!(!report.saved && report.lost, "{report:?}");
    assert!(report.next_start().contains("lost"), "{report:?}");
    drop(app);
    lock.release();
    let saved = |x| {
        let chunk = ChunkKey::of(chunk_x(x)).unwrap();
        loads.load_blocking(chunk).unwrap().is_some()
    };
    wait_until(WAIT, || saved(0));
    assert!(!saved(1), "never sent, and said so");
    writer.shutdown().unwrap();
}

/// A chunk wanted again leaves the unload class and frees its place under the cap; it keeps
/// its first save.
#[test]
fn a_chunk_wanted_again_leaves_the_unload_class() {
    let mut saves = ChunkSaves::default();
    saves.mark_explored(chunk_x(0));
    saves.mark_explored(chunk_x(1));
    assert!(saves.wants_unload(chunk_x(0), 1));
    assert!(!saves.wants_unload(chunk_x(1), 1), "the cap is reached");
    saves.cancel_unload_wait(chunk_x(0));
    assert_eq!(saves.first_saves.waiting_len(), 0);
    assert!(saves.needs_first_save(chunk_x(0)), "its first save stays");
    saves.mark_explored(chunk_x(2));
    assert!(saves.wants_unload(chunk_x(2), 1), "its place is free again");
}

/// Without a world database, nothing is kept: the journal index is cleared whole with the
/// rest, so its parts stay in step.
#[test]
fn without_a_database_the_journal_index_is_cleared_whole() {
    let mut saves = ChunkSaves::default();
    saves.mark_on_disk(chunk_x(0), 0);
    saves.record(
        [record(chunk_x(0).block(LocalPos::default()), 1)],
        1_000,
        Tick(0),
    );
    assert_eq!(saves.journal_rows(chunk_x(0)), 1);
    saves.discard();
    assert_eq!(saves.journal_rows(chunk_x(0)), 0);
    assert_eq!(saves.journal.total(), 0);
    assert!(
        saves.journal.longest_first().next().is_none()
            && saves.journal.dirty_order().next().is_none()
    );
}

/// Rows read back count their age from the tick the integrating system gives, not from the
/// last tick the resource saw.
#[test]
fn rows_read_back_age_from_the_tick_they_are_loaded_at() {
    let mut saves = ChunkSaves::default();
    saves.set_now(Tick(500));
    saves.mark_on_disk(chunk_x(0), 3);
    assert_eq!(saves.journal.dirty_since(chunk_x(0)), Some(Tick(500)));
}

/// Steps M5 (review) and W5: a checkpoint taken from a cached `ChunkData` with a second and a
/// fluid layer carries them to the database and back: committed, loaded, restored, the cells
/// are whole. Without them, the checkpoint would delete the journal rows that held them.
#[test]
fn a_checkpoint_carries_every_layer_to_the_database_and_back() {
    let temp = TempDir::new("save", "layer_round_trip");
    let WorldDb {
        mut client,
        loads,
        writer,
        ..
    } = WorldDb::open(&temp.db(), DbSettings::default()).unwrap();
    let pos = ChunkPos::new(2, 0, -1);
    let local = LocalPos::new(4, 5, 6).unwrap();
    let mut blocks = ChunkStorage::Uniform(BlockId(3));
    blocks.set(local, BlockId(9));
    blocks.compact();
    let mut parts = ChunkStorage::default();
    parts.set(local, BlockId(11));
    parts.compact();
    let cells = crate::world::ChunkCells {
        parts: Some(parts),
        fluids: Some(ChunkStorage::Uniform(BlockId(12))),
        ..blocks.into()
    };
    let message = crate::world::chunk_data_at(pos, &cells, ChunkRevision(7)).unwrap();
    let checkpoint = checkpoint_from(&message).unwrap();
    assert!(checkpoint.parts.is_some(), "the layer rides the checkpoint");
    client
        .call_blocking(game_persistence::Request::CommitTick(
            game_persistence::TickBatch {
                checkpoints: vec![checkpoint],
                ..Default::default()
            },
        ))
        .unwrap();
    let stored = loads
        .load_blocking(ChunkKey::of(pos).unwrap())
        .unwrap()
        .unwrap();
    let (cells, _) =
        crate::world::acquire::restore(pos, stored, &crate::world::SavedBlocks::Any).unwrap();
    assert_eq!(cells.blocks.get(local), BlockId(9));
    assert_eq!(cells.parts.map(|layer| layer.get(local)), Some(BlockId(11)));
    assert_eq!(cells.fluids, Some(ChunkStorage::Uniform(BlockId(12))));
    writer.shutdown().unwrap();
}

/// A stored sky row (ADR 0042 step L5) rides the tick's batch, keeps its chunk unconfirmed
/// until that batch is confirmed (review of L5c: as a journal row, whatever else the batch
/// holds), counts as unsent, goes whole into a batch a full queue refused, and nothing is
/// kept once the saves halted.
/// Security review of L4/L5: each chunk column's surface row is confirmed by the request that
/// carried its latest row, whatever else is in flight, so the far view can release it while
/// players keep editing; a row recorded while its batch was carried keeps it unconfirmed.
#[test]
fn a_surface_row_is_confirmed_by_the_request_carrying_its_latest_row() {
    use game_persistence::{ColumnKey, SurfaceWrite};

    let messages = messages_with(chunk_x(0), 1, 0);
    let column = ColumnKey::of(0, 0).unwrap();
    let other = ColumnKey::of(1, 0).unwrap();
    let write = |column| SurfaceWrite::new(column, Vec::new()).unwrap();
    let mut saves = ChunkSaves::default();
    saves.record_surface([write(column)]);
    assert!(saves.is_surface_unconfirmed(column));
    assert!(!saves.is_surface_unconfirmed(other));
    saves.send_with(&messages, DUE_ONLY, |request| {
        Err(SendError::Full(Box::new(request)))
    });
    assert!(saves.is_surface_unconfirmed(column), "carried");
    // A newer row while the first one is carried: the carried batch does not confirm it.
    saves.record_surface([write(column), write(other)]);
    saves.send_with(&messages, DUE_ONLY, |_| Ok(RequestId(3)));
    assert!(saves.on_reply(&committed(3, &[])));
    assert!(
        saves.is_surface_unconfirmed(column),
        "its latest row is not sent yet"
    );
    assert!(saves.is_surface_unconfirmed(other));
    saves.send_with(&messages, DUE_ONLY, |_| Ok(RequestId(4)));
    // Another request in flight confirms nothing of it.
    saves.record_surface([write(other)]);
    saves.send_with(&messages, DUE_ONLY, |_| Ok(RequestId(5)));
    assert!(saves.on_reply(&committed(4, &[])));
    assert!(
        !saves.is_surface_unconfirmed(column),
        "confirmed while 5 is in flight"
    );
    assert!(
        saves.is_surface_unconfirmed(other),
        "its latest row rides 5"
    );
    assert!(saves.on_reply(&committed(5, &[])));
    assert!(!saves.is_surface_unconfirmed(other));
}

#[test]
fn a_sky_row_rides_the_batch_and_keeps_its_chunk_unconfirmed() {
    use game_persistence::{SkyRow, SkyWrite};
    use game_voxel::ColumnMask;

    let pos = chunk_x(0);
    let messages = messages_with(pos, 1, 0);
    let mut saves = ChunkSaves::default();
    saves.mark_on_disk(pos, 0);
    let row = SkyRow {
        columns: ColumnMask::FULL,
        generated: ColumnMask::EMPTY,
    };
    saves.record_sky([(pos, Some(row))]);
    assert!(saves.has_unsent());
    assert!(saves.is_unconfirmed(pos));
    saves.send_with(&messages, DUE_ONLY, |request| {
        Err(SendError::Full(Box::new(request)))
    });
    assert!(saves.has_unsent(), "carried");
    let mut sent = None;
    saves.send_with(&messages, DUE_ONLY, |request| {
        sent = Some(request);
        Ok(RequestId(7))
    });
    match sent {
        Some(Request::CommitTick(batch)) => assert_eq!(
            batch.sky,
            vec![SkyWrite {
                chunk: ChunkKey::of(pos).unwrap(),
                row: Some(row),
            }]
        ),
        other => panic!("{other:?}"),
    }
    assert!(!saves.has_unsent());
    assert!(saves.is_unconfirmed(pos));
    assert!(saves.on_reply(&committed(7, &[])));
    assert!(!saves.is_unconfirmed(pos));

    saves.halt("test");
    saves.record_sky([(chunk_x(1), None)]);
    assert!(!saves.has_unsent());
    assert!(!saves.is_unconfirmed(chunk_x(1)));
}

/// Step K16: what time changed of a chunk before it came is journaled when it is little, and saved with
/// the whole chunk when it would fill its journal; never twice.
#[test]
fn what_time_changed_before_a_chunk_came_is_saved_once() {
    let pos = chunk_x(0);
    let edits: Vec<EditRecord> = (1..=4)
        .map(|index| {
            let local = LocalPos::from_index(index).unwrap();
            record(pos.block(local), u32::from(index))
        })
        .collect();
    let saved = |on_disk: Option<usize>, edits: &[EditRecord], most| {
        let mut saves = ChunkSaves::default();
        if let Some(rows) = on_disk {
            saves.mark_on_disk(pos, rows);
        }
        saves.record_arrival(pos, edits, most, Tick(0));
        let unconfirmed = saves.is_unconfirmed(pos);
        let batch = saves.take_batch(&messages_with(pos, 4, 0), DUE_ONLY);
        assert_eq!(batch.is_some(), unconfirmed, "kept until it is on disk");
        let batch = batch.unwrap_or_default();
        let checkpoints: Vec<u32> = batch
            .checkpoints
            .iter()
            .map(|checkpoint| checkpoint.revision.0)
            .collect();
        (batch.edits.len(), checkpoints, saves.journal_rows(pos))
    };
    assert_eq!(saved(Some(2), &edits, 7), (4, vec![], 6));
    assert_eq!(saved(Some(2), &edits, 6), (0, vec![4], 0));
    // Its rows need a checkpoint before them.
    assert_eq!(saved(None, &edits, 7), (0, vec![4], 0));
    assert_eq!(saved(Some(2), &[], 7), (0, vec![], 2));

    let mut halted = ChunkSaves::default();
    halted.halt("test");
    halted.record_arrival(pos, &edits, 7, Tick(0));
    assert!(
        !halted.is_unconfirmed(pos),
        "it may leave: the disk says as much"
    );
}

/// Step K16: the rows of the cells time changes and the chunks that leave with some ride the tick's
/// batch, and keep their chunk from being unloaded or loaded until the request that carries the last
/// of them is confirmed.
#[test]
fn rows_of_timed_cells_ride_the_batch() {
    use game_persistence::TimedRecord;

    let (pos, left) = (chunk_x(0), chunk_x(1));
    let messages = messages_of(0..2);
    let local = LocalPos::from_index(7).unwrap();
    let row = TimedRecord {
        anchor: 12,
        progress: 34,
        speed: 1024,
        seed: 56,
    };
    let write = |record| TimedWrite {
        chunk: ChunkKey::of(pos).unwrap(),
        local,
        record,
    };
    let rows = |record| TimedRows::from([((pos, local), record)]);
    let send = |saves: &mut ChunkSaves, id| {
        let mut sent = None;
        saves.send_with(&messages, DUE_ONLY, |request| {
            sent = Some(request);
            Ok(RequestId(id))
        });
        match sent {
            Some(Request::CommitTick(batch)) => batch,
            other => panic!("{other:?}"),
        }
    };
    let mut saves = ChunkSaves::default();
    saves.mark_on_disk(pos, 0);
    saves.record_timed(rows(Some(row)));
    saves.record_release(left, Some(9));
    assert!(saves.has_unsent());
    assert!(saves.is_unconfirmed(pos) && saves.is_unconfirmed(left));
    saves.send_with(&messages, DUE_ONLY, |request| {
        Err(SendError::Full(Box::new(request)))
    });
    // Behind the batch that waits: only the next one says it.
    saves.record_timed(rows(None));

    let batch = send(&mut saves, 7);
    assert_eq!(batch.timed, [write(Some(row))]);
    let release = TimedRelease {
        chunk: ChunkKey::of(left).unwrap(),
        at: Some(9),
    };
    assert_eq!(batch.released, [release]);
    assert!(saves.on_reply(&committed(7, &[])));
    assert!(!saves.is_unconfirmed(left));
    assert!(saves.is_unconfirmed(pos), "its last row is not on disk");

    assert_eq!(send(&mut saves, 8).timed, [write(None)]);
    assert!(!saves.has_unsent());
    assert!(saves.on_reply(&committed(8, &[])));
    assert!(!saves.is_unconfirmed(pos));

    // One that left as the saves stop is not lost for the run, its release sent or not.
    let (sent, unsent) = (chunk_x(0), chunk_x(1));
    saves.record_release(sent, Some(20));
    assert_eq!(send(&mut saves, 9).released.len(), 1);
    saves.record_release(unsent, Some(21));
    assert!(saves.is_unconfirmed(sent) && saves.is_unconfirmed(unsent));
    saves.halt("test");
    assert!(!saves.is_unconfirmed(sent) && !saves.is_unconfirmed(unsent));
    saves.record_timed(rows(Some(row)));
    saves.record_release(left, None);
    assert!(!saves.has_unsent());
    assert!(!saves.is_unconfirmed(pos) && !saves.is_unconfirmed(left));
}
