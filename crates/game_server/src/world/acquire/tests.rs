//! The acquire rule, the restore of a saved chunk, and blocking acquires against a real world
//! database with a generator that counts its calls.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use game_persistence::{
    Checkpoint, ChunkBlob, ChunkKey, DbError, DbSettings, JournalEdit, Request, StoredChunk,
    TickBatch, WorldDb,
};
use game_protocol::{ChunkPayload, WorldToClient};
use game_voxel::{BlockId, ChunkPos, ChunkRevision, ChunkStorage, LocalPos};

use super::{Acquired, Next, acquire_blocking, decide, restore};
use crate::world::ChunkGenerator;

fn uniform_blob(block: u16) -> ChunkBlob {
    ChunkBlob::from_payload(&ChunkPayload::Uniform(BlockId(block))).unwrap()
}

fn stored(revision: u32, edits: Vec<JournalEdit>) -> StoredChunk {
    StoredChunk {
        revision: ChunkRevision(revision),
        blob: uniform_blob(1),
        edits,
    }
}

fn edit(pos: ChunkPos, revision: u32, index: u16, block: u16) -> JournalEdit {
    JournalEdit {
        chunk: ChunkKey::of(pos).unwrap(),
        revision: ChunkRevision(revision),
        local: LocalPos::from_index(index).unwrap(),
        block: BlockId(block),
    }
}

#[test]
fn only_a_never_saved_chunk_is_generated() {
    assert!(matches!(decide(None), Next::Generate));
    assert!(matches!(decide(Some(Ok(None))), Next::Generate));
    assert!(matches!(
        decide(Some(Ok(Some(stored(1, Vec::new()))))),
        Next::Decode(_)
    ));
    assert!(matches!(
        decide(Some(Err(DbError::Corrupt {
            table: "chunk",
            detail: String::new()
        }))),
        Next::Quarantine(_)
    ));
    // Every other failure is retried, never generated over: the database closing, a busy
    // lock, anything.
    for error in [
        DbError::Closed,
        DbError::JournalHalted,
        DbError::Sql(sqlx::Error::PoolTimedOut),
        DbError::Panicked,
    ] {
        assert!(matches!(decide(Some(Err(error))), Next::Retry(_)));
    }
}

#[test]
fn a_saved_chunk_comes_back_with_its_journal_replayed_at_its_last_revision() {
    let pos = ChunkPos::new(1, 0, -2);
    let (chunk, message) = restore(
        pos,
        stored(4, vec![edit(pos, 5, 10, 2), edit(pos, 6, 11, 3)]),
        16,
    )
    .unwrap();
    assert_eq!(chunk.get(LocalPos::from_index(10).unwrap()), BlockId(2));
    assert_eq!(chunk.get(LocalPos::from_index(11).unwrap()), BlockId(3));
    assert_eq!(chunk.get(LocalPos::from_index(12).unwrap()), BlockId(1));
    let WorldToClient::ChunkData { revision, .. } = message else {
        panic!("{message:?}");
    };
    assert_eq!(revision, ChunkRevision(6));
    // Without a journal, the checkpoint's own revision.
    let (_, message) = restore(pos, stored(4, Vec::new()), 16).unwrap();
    assert!(matches!(
        message,
        WorldToClient::ChunkData {
            revision: ChunkRevision(4),
            ..
        }
    ));
}

#[test]
fn a_saved_chunk_with_an_id_the_world_does_not_have_is_refused() {
    let pos = ChunkPos::new(0, 0, 0);
    // The world has 3 ids (0, 1, 2): block 7 comes from nowhere.
    assert!(restore(pos, stored(1, vec![edit(pos, 2, 0, 7)]), 3).is_err());
    assert!(restore(pos, stored(1, vec![edit(pos, 2, 0, 2)]), 3).is_ok());
}

/// A fresh folder, removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("voxel-acquire-{test}-{}", std::process::id()));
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

/// A generator of stone that counts its calls.
fn counting() -> (ChunkGenerator, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&calls);
    let generator = ChunkGenerator::from_fn(move |_| {
        counted.fetch_add(1, Ordering::Relaxed);
        ChunkStorage::Uniform(BlockId(1))
    });
    (generator, calls)
}

#[test]
fn a_saved_chunk_is_loaded_an_unreadable_one_quarantined_and_neither_is_generated() {
    let temp = TempDir::new("blocking");
    let WorldDb {
        mut client,
        loads,
        writer,
        ..
    } = WorldDb::open(&temp.0.join("world.sqlite"), DbSettings::default()).unwrap();
    let (saved, broken, fresh) = (
        ChunkPos::new(3, 0, 3),
        ChunkPos::new(4, 0, 4),
        ChunkPos::new(5, 0, 5),
    );
    client
        .call_blocking(Request::CommitTick(TickBatch {
            // Journal rows of `broken` without a checkpoint: corruption.
            edits: vec![edit(broken, 1, 0, 2)],
            checkpoints: vec![Checkpoint {
                chunk: ChunkKey::of(saved).unwrap(),
                revision: ChunkRevision(9),
                blob: uniform_blob(2),
            }],
            ..Default::default()
        }))
        .unwrap();
    let (generator, calls) = counting();

    match acquire_blocking(saved, Some(&loads), &generator, 16) {
        Acquired::Loaded(chunk, WorldToClient::ChunkData { revision, .. }, 0) => {
            assert_eq!(chunk, ChunkStorage::Uniform(BlockId(2)));
            assert_eq!(revision, ChunkRevision(9));
        }
        _ => panic!("the saved chunk was not loaded"),
    }
    assert!(matches!(
        acquire_blocking(broken, Some(&loads), &generator, 16),
        Acquired::Quarantined(_)
    ));
    assert_eq!(
        calls.load(Ordering::Relaxed),
        0,
        "nothing saved was generated"
    );

    assert!(matches!(
        acquire_blocking(fresh, Some(&loads), &generator, 16),
        Acquired::Generated(..)
    ));
    assert_eq!(
        calls.load(Ordering::Relaxed),
        1,
        "the never-saved chunk was"
    );
    writer.shutdown().unwrap();
}
