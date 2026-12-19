//! The acquire rule, the restore of a saved chunk, and blocking acquires against a real world
//! database with a generator that counts its calls.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use game_persistence::{
    ChunkBlob, ChunkKey, DbError, DbSettings, JournalEdit, Request, StoredChunk, TickBatch, WorldDb,
};
use game_protocol::{ChunkPayload, WorldToClient};
use game_voxel::{BlockId, ChunkPos, ChunkRevision, ChunkStorage, LocalPos};

use super::{
    Acquired, ChunkCells, Next, RestoreError, SavedBlocks, UnreadableChunk, acquire_blocking,
    decide, restore,
};
use crate::test_support::{TempDir, uniform_checkpoint};
use crate::world::ChunkGenerator;

fn uniform_blob(block: u16) -> ChunkBlob {
    ChunkBlob::from_payload(&ChunkPayload::Uniform(BlockId(block))).unwrap()
}

fn stored(revision: u32, edits: Vec<JournalEdit>) -> StoredChunk {
    StoredChunk {
        revision: ChunkRevision(revision),
        blob: uniform_blob(1),
        parts: None,
        edits,
    }
}

/// The core pack plus an oak slab: two slabs of different materials (step M5).
fn two_slabs() -> Arc<game_voxel::BlockRegistry> {
    let slab = "(color: (1, 1, 1), components: [slab, shape(collision: boxes([(0, 0, 0, 16, 8, \
                16)]))])";
    let files: Vec<(&str, &str)> = game_content::test_support::CORE_BLOCK_FILES
        .iter()
        .copied()
        .chain([("test_oak_slab.ron", slab)])
        .collect();
    Arc::new(
        game_content::load_core_pack(
            game_content::test_support::CORE_DIR,
            game_content::test_support::CORE_MANIFEST,
            &files,
        )
        .unwrap(),
    )
}

fn id(registry: &game_voxel::BlockRegistry, key: &str) -> BlockId {
    registry
        .resolve_name(key)
        .and_then(|full| registry.id_of(&full))
        .unwrap()
}

fn edit(pos: ChunkPos, revision: u32, index: u16, block: u16) -> JournalEdit {
    JournalEdit {
        chunk: ChunkKey::of(pos).unwrap(),
        revision: ChunkRevision(revision),
        local: LocalPos::from_index(index).unwrap(),
        block: BlockId(block),
        second: BlockId::AIR,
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
        &SavedBlocks::Any,
    )
    .unwrap();
    let chunk = chunk.blocks;
    assert_eq!(chunk.get(LocalPos::from_index(10).unwrap()), BlockId(2));
    assert_eq!(chunk.get(LocalPos::from_index(11).unwrap()), BlockId(3));
    assert_eq!(chunk.get(LocalPos::from_index(12).unwrap()), BlockId(1));
    let WorldToClient::ChunkData { revision, .. } = message else {
        panic!("{message:?}");
    };
    assert_eq!(revision, ChunkRevision(6));
    // Without a journal, the checkpoint's own revision.
    let (_, message) = restore(pos, stored(4, Vec::new()), &SavedBlocks::Any).unwrap();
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
    let registry = two_slabs();
    let saved = SavedBlocks::Of(Arc::clone(&registry));
    // One past the world's ids: from nowhere, as a block or as a second part.
    let unknown = u16::try_from(registry.len()).unwrap();
    assert!(matches!(
        restore(pos, stored(1, vec![edit(pos, 2, 0, unknown)]), &saved),
        Err(RestoreError::UnknownBlock(id)) if id == unknown
    ));
    let mut second = edit(pos, 2, 0, 2);
    second.second = BlockId(unknown);
    assert!(matches!(
        restore(pos, stored(1, vec![second]), &saved),
        Err(RestoreError::UnknownBlock(id)) if id == unknown
    ));
    assert!(restore(pos, stored(1, vec![edit(pos, 2, 0, 2)]), &saved).is_ok());
}

/// Step M5: a saved chunk comes back with its second layer, from its checkpoint's layer and
/// its journal's second parts (a part broken since: air again; a layer of air only is no
/// layer), checked pair by pair against the world's registry; the `ChunkData` carries it.
#[test]
fn a_saved_chunk_comes_back_with_its_mixed_cells() {
    let registry = two_slabs();
    let saved = SavedBlocks::Of(Arc::clone(&registry));
    let (stone, oak) = (
        id(&registry, "mossholm:cobblestone_slab[slab=bottom]"),
        id(&registry, "mossholm:test_oak_slab[slab=top]"),
    );
    let pos = ChunkPos::new(0, 0, 0);
    let (a, b) = (
        LocalPos::from_index(5).unwrap(),
        LocalPos::from_index(6).unwrap(),
    );
    let mut blocks = ChunkStorage::default();
    blocks.set(a, stone);
    let mut layer = ChunkStorage::default();
    layer.set(a, oak);
    let blob = |storage: &ChunkStorage| {
        ChunkBlob::from_payload(&ChunkPayload::Encoded(
            game_protocol::EncodedChunk::try_from(storage.encode_compressed().unwrap()).unwrap(),
        ))
        .unwrap()
    };
    let mixed_edit = |revision, local: LocalPos, block, second| JournalEdit {
        chunk: ChunkKey::of(pos).unwrap(),
        revision: ChunkRevision(revision),
        local,
        block,
        second,
    };
    let stored = StoredChunk {
        revision: ChunkRevision(3),
        blob: blob(&blocks),
        parts: Some(blob(&layer)),
        edits: vec![mixed_edit(4, b, stone, oak)],
    };
    let (cells, message) = restore(pos, stored.clone(), &saved).unwrap();
    let parts = cells.parts.expect("a second layer");
    assert_eq!((cells.blocks.get(a), parts.get(a)), (stone, oak));
    assert_eq!((cells.blocks.get(b), parts.get(b)), (stone, oak));
    assert!(matches!(
        message,
        WorldToClient::ChunkData {
            parts: Some(_),
            revision: ChunkRevision(4),
            ..
        }
    ));
    // Both mixed cells broken down to their stone halves since: no layer left.
    let broken = StoredChunk {
        edits: vec![
            mixed_edit(4, a, stone, BlockId::AIR),
            mixed_edit(5, b, stone, BlockId::AIR),
        ],
        ..stored.clone()
    };
    let (cells, message) = restore(pos, broken, &saved).unwrap();
    assert_eq!(cells.parts, None);
    assert!(matches!(
        message,
        WorldToClient::ChunkData { parts: None, .. }
    ));
    // An oak half over air, or under a stone block: no cell, the chunk is refused.
    let stone_block = id(&registry, "mossholm:stone");
    for first in [BlockId::AIR, stone_block] {
        let wrong = StoredChunk {
            edits: vec![mixed_edit(4, b, first, oak)],
            ..stored.clone()
        };
        assert!(matches!(
            restore(pos, wrong, &saved),
            Err(RestoreError::InvalidCell)
        ));
    }
}

/// Characterize the current refusal. Replace this assertion when compatibility
/// gains its own diagnostic. Never silently discard an unresolved half.
#[test]
fn restored_mixed_cell_when_one_material_is_missing() {
    use game_content::test_support::{CORE_BLOCK_FILES, CORE_DIR, CORE_MANIFEST};
    let both = two_slabs();
    let table = game_content::assign_block_ids(&both, &[]).unwrap().new_rows;
    let core = game_content::load_core_pack(CORE_DIR, CORE_MANIFEST, CORE_BLOCK_FILES).unwrap();
    let now = game_content::assign_block_ids(&core, &table).unwrap();
    let low = id(&both, "mossholm:cobblestone_slab[slab=bottom]");
    let high = id(&both, "mossholm:test_oak_slab[slab=top]");
    assert!(now.registry.contains(high));
    assert!(now.registry.block_type(high).is_none());
    let missing = SavedBlocks::Of(Arc::new(now.registry));
    let pos = ChunkPos::new(0, 0, 0);
    let mut row = edit(pos, 4, 5, low.0);
    row.second = high;
    let mixed = stored(3, vec![row]);
    let single = stored(3, vec![edit(pos, 4, 5, high.0)]);
    assert!(restore(pos, single, &missing).is_ok());
    assert!(matches!(
        restore(pos, mixed.clone(), &missing),
        Err(RestoreError::InvalidCell)
    ));
    let mut replay = mixed.clone();
    replay.edits.push(edit(pos, 5, 5, low.0));
    assert!(restore(pos, replay, &missing).is_ok());
    let original = game_content::assign_block_ids(&both, &table).unwrap();
    let back = SavedBlocks::Of(Arc::new(original.registry));
    let (cells, _) = restore(pos, mixed, &back).unwrap();
    let local = LocalPos::from_index(5).unwrap();
    assert_eq!(cells.blocks.get(local), low);
    assert_eq!(cells.parts.unwrap().get(local), high);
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
    let temp = TempDir::new("acquire", "blocking");
    let WorldDb {
        mut client,
        loads,
        writer,
        ..
    } = WorldDb::open(&temp.db(), DbSettings::default()).unwrap();
    let (saved, broken, fresh) = (
        ChunkPos::new(3, 0, 3),
        ChunkPos::new(4, 0, 4),
        ChunkPos::new(5, 0, 5),
    );
    client
        .call_blocking(Request::CommitTick(TickBatch {
            // Journal rows of `broken` without a checkpoint: corruption.
            edits: vec![edit(broken, 1, 0, 2)],
            checkpoints: vec![uniform_checkpoint(saved, ChunkRevision(9), BlockId(2))],
            ..Default::default()
        }))
        .unwrap();
    let (generator, calls) = counting();

    match acquire_blocking(saved, Some(&loads), &generator, &SavedBlocks::Any) {
        Acquired::Loaded {
            chunk,
            message: WorldToClient::ChunkData { revision, .. },
            journal_rows: 0,
        } => {
            assert_eq!(
                chunk,
                ChunkCells {
                    blocks: ChunkStorage::Uniform(BlockId(2)),
                    parts: None,
                }
            );
            assert_eq!(revision, ChunkRevision(9));
        }
        _ => panic!("the saved chunk was not loaded"),
    }
    assert!(matches!(
        acquire_blocking(broken, Some(&loads), &generator, &SavedBlocks::Any),
        Acquired::Quarantined(UnreadableChunk::Row(DbError::Corrupt { .. }))
    ));
    assert_eq!(
        calls.load(Ordering::Relaxed),
        0,
        "nothing saved was generated"
    );

    assert!(matches!(
        acquire_blocking(fresh, Some(&loads), &generator, &SavedBlocks::Any),
        Acquired::Generated { .. }
    ));
    assert_eq!(
        calls.load(Ordering::Relaxed),
        1,
        "the never-saved chunk was"
    );
    writer.shutdown().unwrap();
}
