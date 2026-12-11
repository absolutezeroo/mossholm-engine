//! Chunk saves, tick side: the first checkpoint goes with the first edit, the pending map is
//! cleared on the exact revision only, a full queue keeps the batch and refuses edits, a
//! failure halts; and a headless app saving to a real world database, read back.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use game_persistence::{
    ChunkKey, DbError, DbSettings, Outcome, Reply, RequestId, SavedChunk, StoredChunk, WorldDb,
};
use game_protocol::{ChunkPayload, WorldToClient};
use game_voxel::{BlockId, BlockPos, ChunkPos, ChunkRevision, ChunkStorage, LocalPos};

use super::*;

fn messages_with(pos: ChunkPos, revision: u32, block: u16) -> ChunkMessages {
    ChunkMessages(BTreeMap::from([(
        pos,
        WorldToClient::ChunkData {
            pos,
            revision: ChunkRevision(revision),
            payload: ChunkPayload::Uniform(BlockId(block)),
        },
    )]))
}

fn record(pos: BlockPos, revision: u32) -> EditRecord {
    EditRecord {
        pos,
        revision: ChunkRevision(revision),
        block: BlockId::AIR,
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
    saves.record([record(BlockPos::new(1, 2, 3), 1)]);
    let batch = saves.take_batch(&messages_with(pos, 1, 0)).unwrap();
    assert_eq!(batch.edits.len(), 1);
    assert_eq!(batch.checkpoints.len(), 1);
    assert_eq!(batch.checkpoints[0].revision, ChunkRevision(1));
    assert!(saves.is_pending(pos));

    saves.record([record(BlockPos::new(1, 2, 4), 2)]);
    let batch = saves.take_batch(&messages_with(pos, 2, 0)).unwrap();
    assert_eq!(batch.edits.len(), 1);
    assert!(batch.checkpoints.is_empty(), "already on disk (queued)");
    // Nothing recorded: nothing to send.
    assert!(saves.take_batch(&messages_with(pos, 2, 0)).is_none());
}

#[test]
fn only_the_confirmation_of_the_queued_revision_clears_a_pending_save() {
    let pos = ChunkPos::new(0, 0, 0);
    let mut saves = ChunkSaves::default();
    saves.pending.insert(pos, ChunkRevision(5));
    saves.commits.extend([RequestId(1), RequestId(2)]);
    // An older checkpoint's confirmation arrives after a newer one was queued.
    assert!(saves.on_reply(&committed(1, &[(pos, 4)])));
    assert!(saves.is_pending(pos));
    assert!(saves.on_reply(&committed(2, &[(pos, 5)])));
    assert!(!saves.is_pending(pos));
    // A reply that is not a commit of this resource is left to others.
    assert!(!saves.on_reply(&committed(3, &[(pos, 5)])));
    assert!(saves.accepts_edits());
}

#[test]
fn a_failed_commit_halts_the_saves_and_refuses_edits() {
    for result in [
        Err(DbError::JournalHalted),
        Err(DbError::InvalidBatch("bad".to_owned())),
        Ok(Outcome::Flushed),
    ] {
        let mut saves = ChunkSaves::default();
        saves.commits.insert(RequestId(7));
        assert!(saves.on_reply(&Reply {
            id: RequestId(7),
            result,
        }));
        assert!(saves.halted());
        assert!(!saves.accepts_edits());
        // Halted: nothing more is sent, and nothing is held for the final save.
        saves.record([record(BlockPos::new(0, 0, 0), 1)]);
        assert!(!saves.has_unsent());
    }
}

/// A fresh folder, removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("voxel-saves-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn wait(mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "not reached in time");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// A headless app that journals two ticks of edits of one chunk to a real world database;
/// read back, the chunk is its first checkpoint (with the first tick's two edits, at the
/// last one's revision) and the second tick's journal row.
#[test]
fn edits_reach_the_world_database_as_a_checkpoint_and_its_journal() {
    let temp = TempDir::new("app");
    let WorldDb {
        client,
        loads,
        writer,
        ..
    } = WorldDb::open(&temp.0.join("world.sqlite"), DbSettings::default()).unwrap();
    let pos = ChunkPos::new(2, 0, -1);
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_plugins(plugin)
        .add_plugins(super::super::database::plugin)
        .insert_resource(WorldDatabase(client))
        .insert_resource(messages_with(pos, 1, 4));
    let cell = pos.block(LocalPos::new(1, 1, 1).unwrap());
    let other = pos.block(LocalPos::new(2, 1, 1).unwrap());

    // Tick 1: two edits of the never-saved chunk, to revisions 1 and 2 (the cached chunk is
    // at revision 2 after them): the checkpoint must be at the last one's revision.
    app.insert_resource(messages_with(pos, 2, 4));
    app.world_mut()
        .resource_mut::<ChunkSaves>()
        .record([record(cell, 1), record(cell, 2)]);
    app.update();
    wait(|| {
        app.update();
        !app.world().resource::<ChunkSaves>().is_pending(pos)
    });
    // Tick 2: an edit to revision 3.
    app.insert_resource(messages_with(pos, 3, 4));
    app.world_mut()
        .resource_mut::<ChunkSaves>()
        .record([record(other, 3)]);
    app.update();
    wait(|| {
        app.update();
        app.world().resource::<ChunkSaves>().commits.is_empty()
    });
    assert!(app.world().resource::<ChunkSaves>().accepts_edits());

    loads.try_load(ChunkKey::of(pos).unwrap()).unwrap();
    let mut loaded = None;
    wait(|| {
        loaded = loads.try_recv().unwrap();
        loaded.is_some()
    });
    let StoredChunk {
        revision,
        blob,
        edits,
    } = loaded.unwrap().result.unwrap().unwrap();
    assert_eq!(revision, ChunkRevision(2));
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
    use sqlx::{ConnectOptions, Connection};

    let temp = TempDir::new("full");
    let path = temp.0.join("world.sqlite");
    let settings = DbSettings {
        busy_timeout: Duration::from_secs(20),
        queue_capacity: 1,
        ..DbSettings::default()
    };
    let WorldDb {
        mut client, writer, ..
    } = WorldDb::open(&path, settings).unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let mut blocker = runtime.block_on(async {
        let mut blocker = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&path)
            .connect()
            .await
            .unwrap();
        sqlx::query("BEGIN IMMEDIATE")
            .execute(&mut blocker)
            .await
            .unwrap();
        blocker
    });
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
        saves.record([record(pos.block(LocalPos::new(0, 0, 0).unwrap()), 1)]);
        saves.send(&mut client, &messages);
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!saves.accepts_edits(), "behind: edits refused");
    assert!(saves.has_unsent());

    runtime.block_on(async {
        sqlx::query("COMMIT").execute(&mut blocker).await.unwrap();
        blocker.close().await.unwrap();
    });
    // The replies make room; the kept batch goes first, then edits are accepted again.
    wait(|| {
        while let Some(reply) = client.try_recv().unwrap() {
            assert!(saves.on_reply(&reply), "{reply:?}");
        }
        saves.send(&mut client, &messages);
        saves.accepts_edits()
    });
    wait(|| {
        while let Some(reply) = client.try_recv().unwrap() {
            assert!(saves.on_reply(&reply), "{reply:?}");
        }
        saves.commits.is_empty()
    });
    assert!(!saves.halted());
    assert!((0..3).all(|x| !saves.is_pending(ChunkPos::new(x, 0, 0))));
    writer.shutdown().unwrap();
}

#[test]
fn an_edited_chunk_without_bytes_halts_the_saves() {
    let mut saves = ChunkSaves::default();
    saves.record([record(BlockPos::new(0, 0, 0), 1)]);
    // No cached message for the chunk: its checkpoint cannot be built.
    assert!(saves.take_batch(&ChunkMessages::default()).is_none());
    assert!(saves.halted());
    assert!(!saves.accepts_edits());
    assert!(!saves.has_unsent());
}
