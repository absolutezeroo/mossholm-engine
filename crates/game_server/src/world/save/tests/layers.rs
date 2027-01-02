//! What rides with a chunk: its second parts, its fluids, its sky, its surface, its timed cells.

use crate::mechanisms::{EditRecord, TimedRows};
use game_sim::VoxelWorld;
use std::collections::BTreeSet;

use game_persistence::{
    ChunkKey, DbSettings, RealmId, Request, RequestId, SendError, TimedRelease, TimedWrite, WorldDb,
};
use game_voxel::{BlockId, BlockPos, ChunkPos, ChunkRevision, ChunkStorage, LocalPos};

use super::scheduler::scheduler;
use super::{
    DUE_ONLY, checkpointed, chunk_x, committed, in_main, messages_of, messages_with, record,
};
use crate::test_support::TempDir;
use crate::world::save::*;

/// A mixed cell's change is journaled with its second part (in M4, before the
/// journal carried one, the saves halted instead).
#[test]
fn a_mixed_cell_is_journaled_with_its_second_part() {
    let mut saves = ChunkSaves::default();
    saves.of_mut(RealmId::MAIN).record(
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
            .rows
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
    saves.of_mut(RealmId::MAIN).record(
        (0..count).map(|x| record(chunk_x(x).block(LocalPos::default()), 1)),
        DEFAULT_CHECKPOINT_EDITS,
        Tick(0),
    );
    let mut room = Encodings::default();
    let bytes = CurrentBytes::new(&mut messages, &mut stale, &world, &mut room);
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
        saves.of_mut(RealmId::MAIN).mark_explored(chunk_x(x));
    }
    let mut saved = BTreeSet::new();
    for expected in [MAX_ENCODES_PER_TICK, 4] {
        let mut room = Encodings::default();
        let bytes = CurrentBytes::new(&mut messages, &mut stale, &world, &mut room);
        let batch = saves
            .take_batch(bytes, scheduler(64, usize::MAX, 0))
            .unwrap();
        assert_eq!(batch.checkpoints.len(), expected);
        assert!(became_7(&batch));
        saved.extend(checkpointed(&batch));
    }
    assert_eq!(saved, (0..count).map(chunk_x).collect::<BTreeSet<_>>());
}

/// Rows read back count their age from the tick the integrating system gives, not from the
/// last tick the resource saw.
#[test]
fn rows_read_back_age_from_the_tick_they_are_loaded_at() {
    let mut saves = ChunkSaves::default();
    saves.set_now(Tick(500));
    saves.of_mut(RealmId::MAIN).mark_on_disk(chunk_x(0), 3);
    assert_eq!(
        saves.journal.dirty_since(in_main(chunk_x(0))),
        Some(Tick(500))
    );
}

/// A checkpoint taken from a cached `ChunkData` with a second and a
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
    let checkpoint = checkpoint_from(RealmId::MAIN, &message).unwrap();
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
        .load_blocking(ChunkKey::main(pos).unwrap())
        .unwrap()
        .unwrap();
    let (cells, _) =
        crate::world::acquire::restore(pos, stored, &crate::world::SavedBlocks::Any).unwrap();
    assert_eq!(cells.blocks.get(local), BlockId(9));
    assert_eq!(cells.parts.map(|layer| layer.get(local)), Some(BlockId(11)));
    assert_eq!(cells.fluids, Some(ChunkStorage::Uniform(BlockId(12))));
    writer.shutdown().unwrap();
}

/// A stored sky row (ADR 0042) rides the tick's batch, keeps its chunk unconfirmed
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
    let column = ColumnKey::main(0, 0).unwrap();
    let other = ColumnKey::main(1, 0).unwrap();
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
    use game_voxel::chunk::ColumnMask;

    let pos = chunk_x(0);
    let messages = messages_with(pos, 1, 0);
    let mut saves = ChunkSaves::default();
    saves.of_mut(RealmId::MAIN).mark_on_disk(pos, 0);
    let row = SkyRow {
        columns: ColumnMask::FULL,
        generated: ColumnMask::EMPTY,
    };
    saves.of_mut(RealmId::MAIN).record_sky([(pos, Some(row))]);
    assert!(saves.has_unsent());
    assert!(saves.of(RealmId::MAIN).is_unconfirmed(pos));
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
                chunk: ChunkKey::main(pos).unwrap(),
                row: Some(row),
            }]
        ),
        other => panic!("{other:?}"),
    }
    assert!(!saves.has_unsent());
    assert!(saves.of(RealmId::MAIN).is_unconfirmed(pos));
    assert!(saves.on_reply(&committed(7, &[])));
    assert!(!saves.of(RealmId::MAIN).is_unconfirmed(pos));

    saves.halt("test");
    saves.of_mut(RealmId::MAIN).record_sky([(chunk_x(1), None)]);
    assert!(!saves.has_unsent());
    assert!(!saves.of(RealmId::MAIN).is_unconfirmed(chunk_x(1)));
}

/// What time changed of a chunk before it came is journaled when it is little, and saved with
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
            saves.of_mut(RealmId::MAIN).mark_on_disk(pos, rows);
        }
        saves
            .of_mut(RealmId::MAIN)
            .record_arrival(pos, edits, most, Tick(0));
        let unconfirmed = saves.of(RealmId::MAIN).is_unconfirmed(pos);
        let batch = saves.take_batch(&messages_with(pos, 4, 0), DUE_ONLY);
        assert_eq!(batch.is_some(), unconfirmed, "kept until it is on disk");
        let batch = batch.unwrap_or_default();
        let checkpoints: Vec<u32> = batch
            .checkpoints
            .iter()
            .map(|checkpoint| checkpoint.revision.0)
            .collect();
        (
            batch.edits.len(),
            checkpoints,
            saves.of(RealmId::MAIN).journal_rows(pos),
        )
    };
    assert_eq!(saved(Some(2), &edits, 7), (4, vec![], 6));
    assert_eq!(saved(Some(2), &edits, 6), (0, vec![4], 0));
    // Its rows need a checkpoint before them.
    assert_eq!(saved(None, &edits, 7), (0, vec![4], 0));
    assert_eq!(saved(Some(2), &[], 7), (0, vec![], 2));

    let mut halted = ChunkSaves::default();
    halted.halt("test");
    halted
        .of_mut(RealmId::MAIN)
        .record_arrival(pos, &edits, 7, Tick(0));
    assert!(
        !halted.of(RealmId::MAIN).is_unconfirmed(pos),
        "it may leave: the disk says as much"
    );
}

/// The rows of the cells time changes and the chunks that leave with some ride the tick's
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
        chunk: ChunkKey::main(pos).unwrap(),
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
    saves.of_mut(RealmId::MAIN).mark_on_disk(pos, 0);
    saves.of_mut(RealmId::MAIN).record_timed(rows(Some(row)));
    saves.of_mut(RealmId::MAIN).record_release(left, Some(9));
    assert!(saves.has_unsent());
    assert!(
        saves.of(RealmId::MAIN).is_unconfirmed(pos) && saves.of(RealmId::MAIN).is_unconfirmed(left)
    );
    saves.send_with(&messages, DUE_ONLY, |request| {
        Err(SendError::Full(Box::new(request)))
    });
    // Behind the batch that waits: only the next one says it.
    saves.of_mut(RealmId::MAIN).record_timed(rows(None));

    let batch = send(&mut saves, 7);
    assert_eq!(batch.timed, [write(Some(row))]);
    let release = TimedRelease {
        chunk: ChunkKey::main(left).unwrap(),
        at: Some(9),
    };
    assert_eq!(batch.released, [release]);
    assert!(saves.on_reply(&committed(7, &[])));
    assert!(!saves.of(RealmId::MAIN).is_unconfirmed(left));
    assert!(
        saves.of(RealmId::MAIN).is_unconfirmed(pos),
        "its last row is not on disk"
    );

    assert_eq!(send(&mut saves, 8).timed, [write(None)]);
    assert!(!saves.has_unsent());
    assert!(saves.on_reply(&committed(8, &[])));
    assert!(!saves.of(RealmId::MAIN).is_unconfirmed(pos));

    // One that left as the saves stop is not lost for the run, its release sent or not.
    let (sent, unsent) = (chunk_x(0), chunk_x(1));
    saves.of_mut(RealmId::MAIN).record_release(sent, Some(20));
    assert_eq!(send(&mut saves, 9).released.len(), 1);
    saves.of_mut(RealmId::MAIN).record_release(unsent, Some(21));
    assert!(
        saves.of(RealmId::MAIN).is_unconfirmed(sent)
            && saves.of(RealmId::MAIN).is_unconfirmed(unsent)
    );
    saves.halt("test");
    assert!(
        !saves.of(RealmId::MAIN).is_unconfirmed(sent)
            && !saves.of(RealmId::MAIN).is_unconfirmed(unsent)
    );
    saves.of_mut(RealmId::MAIN).record_timed(rows(Some(row)));
    saves.of_mut(RealmId::MAIN).record_release(left, None);
    assert!(!saves.has_unsent());
    assert!(
        !saves.of(RealmId::MAIN).is_unconfirmed(pos)
            && !saves.of(RealmId::MAIN).is_unconfirmed(left)
    );
}

/// Two writes of one creature in a tick are one, which keeps unconfirmed every chunk its row was in.
#[test]
fn the_last_write_of_a_creature_stands_for_those_before_it() {
    use game_persistence::{ChunkKey, CreatureKey, CreatureRecord, CreatureWrite};

    let chunk = |x| ChunkPos::new(x, 0, 0);
    let key = |x| ChunkKey::main(chunk(x)).unwrap();
    let goes = |from: Vec<i32>, to: i32| CreatureWrite {
        key: CreatureKey::new(1).unwrap(),
        from: from.into_iter().map(key).collect(),
        now: Some((
            key(to),
            CreatureRecord {
                kind: "a:grazer".to_owned(),
                at: game_voxel::SubBlockPos::new(to, 0, 0),
                yaw: 0,
                born: 0,
                saved: 0,
                mother: None,
                became: 0,
                sooner: 0,
                home: None,
                gauges: Vec::new(),
                trusts: Vec::new(),
                statuses: Vec::new(),
                coat: None,
                traits: Vec::new(),
                data: None,
            },
        )),
    };
    let mut saves = ChunkSaves::default();
    saves.record_creature(goes(vec![0], 1), |_| true);
    saves.record_creature(goes(vec![1], 2), |chunk| chunk.pos.x != 2);
    assert!((0..=2).all(|x| saves.of(RealmId::MAIN).is_unconfirmed(chunk(x))));
    assert!(!saves.of(RealmId::MAIN).is_unconfirmed(chunk(3)));
    assert_eq!(saves.leaving, BTreeSet::from([in_main(chunk(2))]));
    let batch = (saves.take_batch(&ChunkMessages::default(), DUE_ONLY)).unwrap();
    assert_eq!(batch.creatures, [goes(vec![0, 1], 2)]);
}
