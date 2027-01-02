//! Chunk saves, tick side: the first checkpoint goes with the first edit, the unconfirmed map
//! covers journal rows and a carried batch and is cleared by the exact request only, a full
//! queue keeps the batch and refuses edits, a failure halts; the checkpoint scheduler's
//! classes, budget and rules; and a headless app saving to a real world database, read back.

mod halts;
mod kinds;
mod layers;
mod marks;
mod realms;
mod scheduler;

use crate::mechanisms::EditRecord;
use crate::realm::{MainState as _, RealmBlocks};
use std::collections::BTreeMap;
use std::time::Duration;

use game_persistence::{
    ChunkKey, DbSettings, Outcome, RealmId, Reply, RequestId, SavedChunk, StoredChunk, StoredTimed,
    WorldDb,
};
use game_protocol::{ChunkPayload, WorldToClient};
use game_voxel::{BlockId, BlockPos, ChunkPos, ChunkRevision, ChunkStorage, LocalPos};

use super::*;
use crate::test_support::{TempDir, wait_until};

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
            biomes: game_protocol::ChunkBiomes::default(),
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

/// The chunk at `pos` of the main realm.
fn in_main(pos: ChunkPos) -> RealmChunk {
    RealmChunk {
        realm: RealmId::MAIN,
        pos,
    }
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
                    chunk: ChunkKey::main(pos).unwrap(),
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
    saves.of_mut(RealmId::MAIN).record(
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
        saves.confirmations.entry(in_main(pos)),
        Some(None),
        "recorded, not sent"
    );

    saves.of_mut(RealmId::MAIN).record(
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
    saves.of_mut(RealmId::MAIN).mark_on_disk(pos, 2);
    saves
        .of_mut(RealmId::MAIN)
        .record([record(BlockPos::new(0, 0, 0), 11)], 4, Tick(0));
    let batch = saves
        .take_batch(&messages_with(pos, 11, 0), DUE_ONLY)
        .unwrap();
    assert!(batch.checkpoints.is_empty(), "3 rows: below the threshold");
    saves
        .of_mut(RealmId::MAIN)
        .record([record(BlockPos::new(0, 0, 1), 12)], 4, Tick(0));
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
        saves
            .of_mut(RealmId::MAIN)
            .record([record(cell, revision)], 4, Tick(0));
        let batch = saves
            .take_batch(&messages_with(pos, revision, 0), DUE_ONLY)
            .unwrap();
        assert!(
            batch.checkpoints.is_empty(),
            "row {} after the checkpoint",
            i + 1
        );
    }
    saves
        .of_mut(RealmId::MAIN)
        .record([record(BlockPos::new(0, 2, 0), 16)], 4, Tick(0));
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
    saves.of_mut(RealmId::MAIN).mark_on_disk(pos, 0);
    let mut since = 0_usize;
    for revision in 1..=1_000_u32 {
        saves
            .of_mut(RealmId::MAIN)
            .record([record(BlockPos::new(0, 0, 0), revision)], 8, Tick(0));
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
    saves.of_mut(RealmId::MAIN).mark_on_disk(pos, 3);
    saves.of_mut(RealmId::MAIN).forget(pos);
    assert!(saves.on_disk.is_empty() && saves.journal.known_len() == 0);
    saves.of_mut(RealmId::MAIN).record(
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
    saves.of_mut(RealmId::MAIN).mark_on_disk(pos, 0);
    assert!(!saves.of(RealmId::MAIN).is_unconfirmed(pos));
    saves.of_mut(RealmId::MAIN).record(
        [record(BlockPos::new(0, 0, 0), 1)],
        DEFAULT_CHECKPOINT_EDITS,
        Tick(0),
    );
    let batch = saves
        .take_batch(&messages_with(pos, 1, 0), DUE_ONLY)
        .unwrap();
    assert!(batch.checkpoints.is_empty(), "on disk: a row only");
    assert!(saves.of(RealmId::MAIN).is_unconfirmed(pos));
}

/// Only the confirmation of the request carrying a chunk's latest save clears it: an older
/// request's confirmation (the writer is FIFO, it always comes first) leaves it unconfirmed.
#[test]
fn only_the_confirmation_of_the_last_request_clears_an_unconfirmed_chunk() {
    let (pos, other) = (chunk_x(0), chunk_x(1));
    let mut saves = ChunkSaves::default();
    saves
        .confirmations
        .sent(RequestId(1), vec![in_main(pos), in_main(other)]);
    saves.confirmations.sent(RequestId(2), vec![in_main(pos)]);
    assert!(saves.on_reply(&committed(1, &[])));
    assert!(
        saves.of(RealmId::MAIN).is_unconfirmed(pos),
        "a later request carries its save"
    );
    assert!(!saves.of(RealmId::MAIN).is_unconfirmed(other));
    assert!(saves.on_reply(&committed(2, &[])));
    assert!(!saves.of(RealmId::MAIN).is_unconfirmed(pos));
    // A reply that is not a commit of this resource is left to others.
    assert!(!saves.on_reply(&committed(3, &[])));
    assert!(saves.accepts_edits());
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
        .add_plugins(crate::opening::plugin)
        .init_resource::<WorldLimits>()
        .init_resource::<Tick>()
        .init_main::<RealmBlocks>()
        .init_main::<StaleChunks>()
        .insert_resource(WorldDatabase(client))
        .insert_main(messages_with(pos, 1, 4));
    let cell = pos.block(LocalPos::new(1, 1, 1).unwrap());
    let other = pos.block(LocalPos::new(2, 1, 1).unwrap());

    // Tick 1: two edits of the never-saved chunk, to revisions 1 and 2 (the cached chunk is
    // at revision 2 after them): the checkpoint must be at the last one's revision.
    app.insert_main(messages_with(pos, 2, 4));
    app.world_mut()
        .resource_mut::<ChunkSaves>()
        .of_mut(RealmId::MAIN)
        .record(
            [record(cell, 1), record(cell, 2)],
            DEFAULT_CHECKPOINT_EDITS,
            Tick(0),
        );
    app.update();
    wait_until(WAIT, || {
        app.update();
        !app.world()
            .resource::<ChunkSaves>()
            .of(RealmId::MAIN)
            .is_unconfirmed(pos)
    });
    // Tick 2: an edit to revision 3, a journal row only.
    app.insert_main(messages_with(pos, 3, 4));
    app.world_mut()
        .resource_mut::<ChunkSaves>()
        .of_mut(RealmId::MAIN)
        .record([record(other, 3)], DEFAULT_CHECKPOINT_EDITS, Tick(0));
    app.update();
    // Sent in this update's `PostUpdate`; its reply is drained in a later update's `First`.
    assert!(
        app.world()
            .resource::<ChunkSaves>()
            .of(RealmId::MAIN)
            .is_unconfirmed(pos)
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
    assert!(saves.accepts_edits());
    assert!(
        !saves.of(RealmId::MAIN).is_unconfirmed(pos),
        "the journal row is confirmed"
    );

    let StoredChunk {
        revision,
        blob,
        parts,
        fluids,
        timed,
        edits,
        data: _,
        work: _,
        held: _,
    } = loads
        .load_blocking(ChunkKey::main(pos).unwrap())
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

/// Data put on a block of a chunk never saved goes with that chunk's checkpoint: a load reads no
/// data of a chunk it has to generate. A saved chunk gets the row alone.
#[test]
fn the_data_of_a_block_never_goes_without_its_chunk_on_disk() {
    let pos = ChunkPos::new(0, 0, 0);
    let local = BlockPos::new(1, 2, 3).split().1;
    let mut saves = ChunkSaves::default();
    saves
        .of_mut(RealmId::MAIN)
        .record_data(pos, local, Some(vec![1]));
    assert!(saves.of(RealmId::MAIN).is_unconfirmed(pos));
    let batch = saves
        .take_batch(&messages_with(pos, 0, 0), DUE_ONLY)
        .unwrap();
    assert_eq!(checkpointed(&batch), [pos]);
    assert_eq!(batch.data.len(), 1);
    saves.of_mut(RealmId::MAIN).record_data(pos, local, None);
    let batch = saves
        .take_batch(&messages_with(pos, 0, 0), DUE_ONLY)
        .unwrap();
    assert!(batch.checkpoints.is_empty(), "already on disk (queued)");
    assert_eq!(batch.data.len(), 1);
    assert_eq!(batch.data[0].data, None);
}
