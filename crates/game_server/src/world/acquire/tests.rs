//! The acquire rule, the restore of a saved chunk, and blocking acquires against a real world
//! database with a generator that counts its calls.

use crate::realm::RealmChunk;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use game_persistence::{
    ChunkBlob, ChunkKey, DbError, DbSettings, JournalEdit, Request, StoredChunk, StoredTimed,
    TickBatch, WorldDb,
};
use game_protocol::{ChunkPayload, WorldToClient};
use game_voxel::{BlockId, Cell, ChunkPos, ChunkRevision, ChunkStorage, LocalPos};

use super::{
    Acquired, ChunkCells, Next, RestoreError, SavedBlocks, UnreadableChunk, acquire_blocking,
    decide, finish, restore, sky_rows,
};
use crate::mechanisms::{ChunkOwes, ContentRules};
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
        fluids: None,
        timed: StoredTimed::default(),
        edits,
        data: Default::default(),
        work: Default::default(),
        held: Default::default(),
    }
}

/// The shipped packs plus an oak slab: two slabs of different materials.
fn two_slabs() -> Arc<game_voxel::BlockRegistry> {
    let slab = "(color: (1, 1, 1), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, \
                16)]))])";
    let files: Vec<(&str, &str)> = game_content::test_support::GAME_BLOCK_FILES
        .iter()
        .copied()
        .chain([("test_oak_slab.ron", slab)])
        .collect();
    Arc::new(
        game_content::test_support::shipped_with(&files)
            .unwrap()
            .registry,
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
        chunk: ChunkKey::main(pos).unwrap(),
        revision: ChunkRevision(revision),
        local: LocalPos::from_index(index).unwrap(),
        block: BlockId(block),
        second: BlockId::AIR,
        fluid: BlockId::AIR,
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
    let saved = SavedBlocks::of(Arc::clone(&registry));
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

/// A saved chunk comes back with its second layer, from its checkpoint's layer and
/// its journal's second parts (a part broken since: air again; a layer of air only is no
/// layer), checked pair by pair against the world's registry; the `ChunkData` carries it.
#[test]
fn a_saved_chunk_comes_back_with_its_mixed_cells() {
    let registry = two_slabs();
    let saved = SavedBlocks::of(Arc::clone(&registry));
    let (stone, oak) = (
        id(
            &registry,
            "mossholm_survival:cobblestone_slab[half_cell=bottom]",
        ),
        id(&registry, "mossholm_survival:test_oak_slab[half_cell=top]"),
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
        chunk: ChunkKey::main(pos).unwrap(),
        revision: ChunkRevision(revision),
        local,
        block,
        second,
        fluid: BlockId::AIR,
    };
    let stored = StoredChunk {
        revision: ChunkRevision(3),
        blob: blob(&blocks),
        parts: Some(blob(&layer)),
        fluids: None,
        timed: StoredTimed::default(),
        edits: vec![mixed_edit(4, b, stone, oak)],
        data: Default::default(),
        work: Default::default(),
        held: Default::default(),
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
    let stone_block = id(&registry, "mossholm_survival:stone");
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

/// ADR 0037: a mixed cell whose material left the pack
/// is still never restored as is (`InvalidCell`: an unresolved half is never discarded
/// silently), and putting the pack back restores it whole; once the person accepts the
/// removal, the missing half goes and the cell that remains is one the world's registry allows,
/// with real slabs, whichever half was missing.
#[test]
fn a_mixed_cell_whose_material_left_the_pack_is_refused_until_its_half_is_removed() {
    let both = two_slabs();
    let table = game_content::blocks::assign_block_ids(&both, &[])
        .unwrap()
        .new_rows;
    let core = game_content::test_support::shipped_registry();
    let now = game_content::blocks::assign_block_ids(&core, &table).unwrap();
    let low = id(
        &both,
        "mossholm_survival:cobblestone_slab[half_cell=bottom]",
    );
    let high = id(&both, "mossholm_survival:test_oak_slab[half_cell=top]");
    let oak_low = id(&both, "mossholm_survival:test_oak_slab[half_cell=bottom]");
    let stone_high = id(&both, "mossholm_survival:cobblestone_slab[half_cell=top]");
    assert!(now.registry.contains(high));
    assert!(now.registry.block_type(high).is_none(), "a placeholder");
    let registry = Arc::new(now.registry);
    let missing = SavedBlocks::of(Arc::clone(&registry));
    let pos = ChunkPos::new(0, 0, 0);
    let local = LocalPos::from_index(5).unwrap();
    let gone = |id: BlockId| registry.block_type(id).is_none() && id != BlockId::AIR;
    for (first, second, remains) in [(low, high, low), (oak_low, stone_high, stone_high)] {
        let mut row = edit(pos, 4, 5, first.0);
        row.second = second;
        let mixed = stored(3, vec![row]);
        assert!(matches!(
            restore(pos, mixed.clone(), &missing),
            Err(RestoreError::InvalidCell)
        ));
        // The pack back: the cell whole.
        let original = game_content::blocks::assign_block_ids(&both, &table).unwrap();
        let back = SavedBlocks::of(Arc::new(original.registry));
        let (cells, _) = restore(pos, mixed.clone(), &back).unwrap();
        assert_eq!(
            (cells.blocks.get(local), cells.parts.unwrap().get(local)),
            (first, second)
        );
        // The removal accepted: the half that remains, a cell the registry allows.
        let replayed = super::replay(&mixed).unwrap().cells;
        let cleaned =
            game_voxel::chunk::remove_blocks(&replayed.blocks, replayed.parts.as_ref(), gone)
                .unwrap();
        let cell = Cell {
            first: cleaned.blocks.get(local),
            second: cleaned
                .parts
                .as_ref()
                .map_or(BlockId::AIR, |parts| parts.get(local)),
        };
        assert_eq!(cell, Cell::single(remains));
        assert!(registry.is_normal_cell(cell));
        assert!(cleaned.parts.is_none());
    }
}

/// ADR 0047: a saved chunk comes back with its fluid layer, from its checkpoint and
/// its journal, checked against the world's registry: a fluid whose cell no longer holds one is
/// displaced (a pack may have changed the block's type), while a block in the fluid layer or a
/// fluid among the blocks is corruption.
#[test]
fn a_saved_chunk_comes_back_with_its_fluids() {
    let registry = two_slabs();
    let saved = SavedBlocks::of(Arc::clone(&registry));
    let fluid = id(&registry, "mossholm_survival:water");
    let stone = id(&registry, "mossholm_survival:stone");
    let pos = ChunkPos::new(0, 0, 0);
    let at = |index| LocalPos::from_index(index).unwrap();
    let wet = |revision, index, block, fluid| JournalEdit {
        fluid,
        ..edit(pos, revision, index, block)
    };
    let sea = StoredChunk {
        blob: uniform_blob(0),
        fluids: Some(uniform_blob(fluid.0)),
        ..stored(3, vec![wet(4, 5, stone.0, BlockId::AIR)])
    };
    let (cells, message) = restore(pos, sea.clone(), &saved).unwrap();
    let fluids = cells.fluids.expect("a fluid layer");
    assert_eq!(
        (fluids.get(at(5)), fluids.get(at(6))),
        (BlockId::AIR, fluid)
    );
    assert!(matches!(
        message,
        WorldToClient::ChunkData {
            fluids: Some(_),
            ..
        }
    ));
    // A layer born in the journal, and one emptied by it.
    let journal = |edits| StoredChunk {
        blob: uniform_blob(0),
        ..stored(3, edits)
    };
    let (cells, _) = restore(pos, journal(vec![wet(4, 7, 0, fluid)]), &saved).unwrap();
    assert_eq!(cells.fluids.map(|layer| layer.get(at(7))), Some(fluid));
    let dried = vec![wet(4, 7, 0, fluid), wet(5, 7, 0, BlockId::AIR)];
    let (cells, _) = restore(pos, journal(dried), &saved).unwrap();
    assert_eq!(cells.fluids, None);
    // A solid block over the fluid: displaced there only.
    let held = StoredChunk {
        edits: vec![wet(4, 5, stone.0, fluid)],
        ..sea.clone()
    };
    let fluids = restore(pos, held, &saved).unwrap().0.fluids.unwrap();
    assert_eq!(
        (fluids.get(at(5)), fluids.get(at(6))),
        (BlockId::AIR, fluid)
    );
    // Corruption, even when a displaced fluid comes first.
    for (index, wrong) in [
        (6, wet(4, 6, 0, stone)),
        (0, wet(4, 0, fluid.0, BlockId::AIR)),
    ] {
        let chunk = StoredChunk {
            edits: vec![wet(3, 5, stone.0, fluid), wrong],
            ..sea.clone()
        };
        assert!(
            matches!(restore(pos, chunk, &saved), Err(RestoreError::Fluids(_))),
            "cell {index}"
        );
    }
    let unknown = u16::try_from(registry.len()).unwrap();
    let chunk = journal(vec![wet(4, 7, 0, BlockId(unknown))]);
    assert!(matches!(
        restore(pos, chunk, &saved),
        Err(RestoreError::UnknownBlock(id)) if id == unknown
    ));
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

    match acquire_blocking(
        RealmChunk::main(saved),
        Some(&loads),
        &generator,
        &SavedBlocks::Any,
    ) {
        Acquired::Loaded {
            chunk,
            message: WorldToClient::ChunkData { revision, .. },
            journal_rows: 0,
            ..
        } => {
            assert_eq!(
                chunk,
                ChunkCells {
                    blocks: ChunkStorage::Uniform(BlockId(2)),
                    parts: None,
                    fluids: None,
                }
            );
            assert_eq!(revision, ChunkRevision(9));
        }
        _ => panic!("the saved chunk was not loaded"),
    }
    assert!(matches!(
        acquire_blocking(
            RealmChunk::main(broken),
            Some(&loads),
            &generator,
            &SavedBlocks::Any
        ),
        Acquired::Quarantined(UnreadableChunk::Row(DbError::Corrupt { .. }))
    ));
    assert_eq!(
        calls.load(Ordering::Relaxed),
        0,
        "nothing saved was generated"
    );

    assert!(matches!(
        acquire_blocking(
            RealmChunk::main(fresh),
            Some(&loads),
            &generator,
            &SavedBlocks::Any
        ),
        Acquired::Generated { .. }
    ));
    assert_eq!(
        calls.load(Ordering::Relaxed),
        1,
        "the never-saved chunk was"
    );
    writer.shutdown().unwrap();
}

/// ADR 0042: a sky load that failed for a while is acquired again, never generated
/// without its rows; an unreadable row is ignored (the chunk still loads); rows read come with
/// the chunk.
#[test]
fn a_sky_answer_is_retried_ignored_or_carried() {
    use game_persistence::SkyRow;
    use game_voxel::chunk::ColumnMask;

    let generator = ChunkGenerator::from_fn(|_| ChunkStorage::Uniform(BlockId::AIR));
    let pos = ChunkPos::new(0, 0, 0);
    let above = ChunkPos::new(0, 1, 0);
    let row = SkyRow {
        columns: ColumnMask::FULL,
        generated: ColumnMask::EMPTY,
    };
    let acquired = |answer| {
        finish(
            pos,
            Next::Generate,
            &generator,
            &SavedBlocks::Any,
            sky_rows(pos, answer),
        )
    };
    assert!(matches!(
        acquired(Some(Err(DbError::Closed))),
        Acquired::Retry(DbError::Closed)
    ));
    let corrupt = DbError::Corrupt {
        table: "chunk_sky",
        detail: "a mask of 3 bytes".to_owned(),
    };
    assert!(matches!(
        acquired(Some(Err(corrupt))),
        Acquired::Generated { sky, .. } if sky.rows.is_empty()
    ));
    let read = vec![(ChunkKey::main(above).unwrap(), row)];
    assert!(matches!(
        acquired(Some(Ok(read))),
        Acquired::Generated { sky, .. } if sky.rows == vec![(above, row)]
    ));
    assert!(matches!(acquired(None), Acquired::Generated { .. }));
    // A load that failed is retried whatever the sky said.
    assert!(matches!(
        finish(
            pos,
            Next::Retry(DbError::Closed),
            &generator,
            &SavedBlocks::Any,
            sky_rows(pos, Some(Ok(Vec::new()))),
        ),
        Acquired::Retry(_)
    ));
}

/// ADR 0041: a chunk saved with a pressed block, whatever stopped its time, comes back with the
/// cell it owes; so does a generated one, and one without such a block owes nothing.
#[test]
fn a_chunk_tells_what_it_owes_a_change_back() {
    let temp = TempDir::new("acquire", "reverts");
    let WorldDb {
        mut client,
        loads,
        writer,
        ..
    } = WorldDb::open(&temp.db(), DbSettings::default()).unwrap();
    let packs = game_content::test_support::shipped();
    let rules = crate::mechanisms::RevertRules::new(&packs.rules.reverts, &packs.registry);
    let rules = ContentRules {
        reverts: Arc::new(rules),
        ..ContentRules::default()
    };
    let key = "mossholm_survival:stone_button[facing=east,mount=behind,pressed=true]";
    let pressed = id(&packs.registry, key);
    let known = SavedBlocks::of(Arc::new(packs.registry)).with_rules(Arc::new(rules));
    let (saved, plain, fresh) = (
        ChunkPos::new(3, 0, 3),
        ChunkPos::new(4, 0, 4),
        ChunkPos::new(5, 0, 5),
    );
    let batches = [
        TickBatch {
            checkpoints: vec![
                uniform_checkpoint(saved, ChunkRevision(1), BlockId::AIR),
                uniform_checkpoint(plain, ChunkRevision(1), BlockId::AIR),
            ],
            ..Default::default()
        },
        TickBatch {
            edits: vec![edit(saved, 2, 77, pressed.0)],
            ..Default::default()
        },
    ];
    for batch in batches {
        client.call_blocking(Request::CommitTick(batch)).unwrap();
    }
    let generator = ChunkGenerator::from_fn(move |_| {
        let mut blocks = ChunkStorage::default();
        blocks.set(LocalPos::from_index(5).unwrap(), pressed);
        blocks
    });
    let owed = |pos| match acquire_blocking(RealmChunk::main(pos), Some(&loads), &generator, &known)
    {
        Acquired::Loaded { owes, .. } | Acquired::Generated { owes, .. } => owes.reverts,
        _ => panic!("{pos:?} was not acquired"),
    };
    assert_eq!(owed(saved), [LocalPos::from_index(77).unwrap()]);
    assert!(owed(plain).is_empty());
    assert_eq!(owed(fresh), [LocalPos::from_index(5).unwrap()]);
    drop(client);
    drop(loads);
    writer.shutdown().unwrap();
}

/// A chunk that comes back is where the time it was away took it, in its cells, its message
/// and what it tells the sky, with what is to be saved of it; one just generated only begins.
#[test]
fn a_chunk_comes_where_time_took_it() {
    use crate::mechanisms::{TimedRows, TimedRules, TimedWorld};
    use game_persistence::TimedRecord;

    let files: Vec<(&str, &str)> = game_content::test_support::GAME_BLOCK_FILES
        .iter()
        .copied()
        .chain([
            (
                "test_lid.ron",
                "(color: (1, 1, 1), components: [timed(stages: [s(1)],
                    on_complete: becomes(block: \"mossholm_survival:test_mist\"))])",
            ),
            (
                "test_mist.ron",
                "(solid: false, opaque: false, color: (1, 1, 1))",
            ),
            (
                "test_reed.ron",
                "(opaque: false, color: (1, 1, 1), components: [
                    holds_fluid, shape(collision: boxes([(0, 0, 0, 16, 8, 16)])),
                    timed(stages: [s(1)],
                        on_complete: becomes(block: \"mossholm_survival:stone\"))])",
            ),
            (
                "test_sprout.ron",
                "(color: (1, 1, 1), properties: { \"stage\": int(0, 2) }, components: [
                    timed(property: \"stage\", stages: [s(1)])])",
            ),
        ])
        .collect();
    let packs = game_content::test_support::shipped_with(&files).unwrap();
    let registry = Arc::new(packs.registry);
    let rules = TimedRules::new(&packs.rules.timed, &registry, TimedWorld::default());
    let rules = ContentRules {
        timed: Arc::new(rules),
        ..ContentRules::default()
    };
    let saved = SavedBlocks::of(Arc::clone(&registry))
        .with_rules(Arc::new(rules))
        .at(1_000);
    let known = |name: &str| id(&registry, &format!("mossholm_survival:{name}"));
    let pos = ChunkPos::new(2, 1, -3);
    // The lid is over the column (13, 2).
    let [reed, sprout, lid] = [5, 10, 77].map(|index| LocalPos::from_index(index).unwrap());
    let kept = |local| {
        let record = TimedRecord {
            anchor: 100,
            progress: 0,
            speed: 1024,
            seed: 1,
        };
        (local, record)
    };
    let mut filled = edit(pos, 5, 5, known("test_reed").0);
    filled.fluid = known("water");
    let stored = StoredChunk {
        blob: uniform_blob(0),
        timed: StoredTimed {
            cells: [reed, sprout, lid].map(kept).to_vec(),
            released: Some(110),
            // Said once, and no harm done.
            unreadable: 1,
        },
        ..stored(
            4,
            vec![
                filled,
                edit(pos, 6, 10, known("test_sprout[stage=0]").0),
                edit(pos, 7, 77, known("test_lid").0),
            ],
        )
    };
    let sprouts = {
        let sprout_id = known("test_sprout[stage=0]");
        ChunkGenerator::from_fn(move |_| {
            let mut blocks = ChunkStorage::default();
            blocks.set(sprout, sprout_id);
            blocks
        })
    };

    let back = finish(pos, Next::Decode(stored), &sprouts, &saved, Ok(Vec::new()));
    let Acquired::Loaded {
        chunk,
        message,
        journal_rows,
        owes: ChunkOwes { timed, .. },
        sky,
        data: _,
        work: _,
        held: _,
    } = back
    else {
        panic!("not loaded");
    };
    let at = |local| chunk.blocks.get(local);
    assert_eq!(
        [at(reed), at(sprout), at(lid)],
        ["stone", "test_sprout[stage=2]", "test_mist"].map(known)
    );
    assert_eq!(chunk.fluids, None, "no room for a fluid any more");
    let expected = crate::world::chunk_data_at(pos, &chunk, ChunkRevision(10)).unwrap();
    assert_eq!(message, expected);
    assert_eq!(journal_rows, 3, "those on disk");
    let revisions: Vec<u32> = timed.edits.iter().map(|edit| edit.revision.0).collect();
    assert_eq!(revisions, [8, 9, 10]);
    assert!(timed.was_away);
    let gone = [reed, sprout, lid].map(|local| ((pos, local), None));
    let gone = TimedRows::from(gone);
    assert_eq!(timed.rows, gone, "nothing more is to come of them");
    assert!(sky.was.unwrap().contains(13, 2));
    assert!(!sky.blockers.unwrap().contains(13, 2));

    let new = finish(pos, Next::Generate, &sprouts, &saved, Ok(Vec::new()));
    let Acquired::Generated {
        message,
        owes: ChunkOwes { timed, .. },
        sky,
        ..
    } = new
    else {
        panic!("not generated");
    };
    assert!(matches!(
        message,
        WorldToClient::ChunkData {
            revision: ChunkRevision(0),
            ..
        }
    ));
    assert!(timed.edits.is_empty() && sky.was.is_none());
    let row = timed.rows.get(&(pos, sprout)).unwrap().unwrap();
    assert_eq!((timed.rows.len(), row.anchor, row.progress), (1, 1_000, 0));
    assert!(
        timed.was_away,
        "it may have come before, and never been saved"
    );
}

/// The cells that may wait to be taken are looked for in a saved chunk that was changed since
/// it was generated, and in no other.
#[test]
fn only_an_edited_chunk_is_searched_for_what_waits() {
    use crate::mechanisms::{RevertRules, SpreadRules, TimedRules};

    let packs = game_content::test_support::shipped();
    let registry = Arc::new(packs.registry);
    let (timed, reverts) = (TimedRules::default(), RevertRules::default());
    let rules = SpreadRules::new(&packs.rules.spreads, &registry, &timed, &reverts);
    let rules = ContentRules {
        spreads: Arc::new(rules),
        ..ContentRules::default()
    };
    let saved = SavedBlocks::of(Arc::clone(&registry)).with_rules(Arc::new(rules));
    let known = |name: &str| id(&registry, &format!("mossholm_survival:{name}")).0;
    let pos = ChunkPos::new(2, 1, -3);
    // Side by side, far from the chunk's edges.
    let dug = LocalPos::new(16, 16, 16).unwrap();
    let grown = LocalPos::new(17, 16, 16).unwrap();
    let at = |local: LocalPos| u16::try_from(local.index()).unwrap();
    let never = ChunkGenerator::from_fn(|pos| panic!("generated {pos:?}"));
    let bare = |stored: StoredChunk| match finish(
        pos,
        Next::Decode(stored),
        &never,
        &saved,
        Ok(Vec::new()),
    ) {
        Acquired::Loaded { owes, .. } => owes.bare,
        _ => panic!("not loaded"),
    };

    let edits = vec![
        edit(pos, 5, at(dug), known("dirt")),
        edit(pos, 6, at(grown), known("grass_block")),
    ];
    let blob = uniform_blob(0);
    assert_eq!(
        bare(StoredChunk {
            blob,
            ..stored(4, edits)
        }),
        [dug]
    );
    let blob = uniform_blob(known("dirt"));
    let whole = |revision| StoredChunk {
        blob: blob.clone(),
        ..stored(revision, Vec::new())
    };
    assert!(bare(whole(0)).is_empty(), "as it was generated");
    assert!(!bare(whole(1)).is_empty(), "its edges");
}

/// ADR 0047, amendment of 2026-12-25: what the generator laid is at rest, unless what it was laid by
/// changed; its own cells are then looked at, not only its borders.
#[test]
fn the_fluid_of_a_generated_chunk_is_looked_at_only_when_distrusted() {
    let packs = game_content::test_support::shipped();
    let water = id(&packs.registry, "mossholm_survival:water");
    let rules = crate::mechanisms::FlowRules::new(
        &packs.rules.fluids,
        &packs.rules.floodable,
        &packs.registry,
    );
    let rules = ContentRules {
        flow: Arc::new(rules),
        ..ContentRules::default()
    };
    let known = SavedBlocks::of(Arc::new(packs.registry)).with_rules(Arc::new(rules));
    // A source in the air.
    let source = LocalPos::new(8, 8, 8).unwrap();
    let mut fluids = ChunkStorage::default();
    fluids.set(source, water);
    let cells = ChunkCells {
        blocks: ChunkStorage::default(),
        parts: None,
        fluids: Some(fluids),
    };
    let flow = |blocks: &SavedBlocks| {
        let pos = ChunkPos::new(0, 0, 0);
        let origin = super::saved_blocks::ChunkOrigin::Generated;
        blocks.owes(pos, &cells, origin, Default::default()).flow
    };
    assert!(flow(&known).is_empty());
    assert_eq!(flow(&known.clone().distrusting_fluid(true)), [source]);
    assert!(
        flow(&known.judging_generated(true)).is_empty(),
        "other blocks changed: its supports are judged, its fluid is not"
    );
}

/// A chunk read back from the database tells the same biomes as the one generated, those of the
/// land, and a sky that names none costs nothing.
#[test]
fn a_saved_chunk_and_a_generated_one_carry_the_same_biomes() {
    let land = Arc::new(crate::test_support::shipped_generator());
    // Every biome named, by its index and one.
    let numbers: Vec<u8> = (0..u8::MAX)
        .take_while(|&index| land.biome_name(game_worldgen::Biome(index)).is_some())
        .map(|index| index + 1)
        .collect();
    let generator = ChunkGenerator::new(Arc::clone(&land));
    let naming = generator.clone().with_biome_numbers(numbers);
    let biomes = |generator: &ChunkGenerator, pos, next| {
        let acquired = finish(pos, next, generator, &SavedBlocks::Any, Ok(Vec::new()));
        let message = match acquired {
            Acquired::Generated { message, .. } | Acquired::Loaded { message, .. } => message,
            _ => panic!("no chunk"),
        };
        match message {
            WorldToClient::ChunkData { biomes, .. } => biomes,
            other => panic!("{other:?}"),
        }
    };
    let mut mixed = 0;
    for x in -8..8 {
        let pos = ChunkPos::new(x * 7, 3, x);
        let new = biomes(&naming, pos, Next::Generate);
        let back = biomes(&naming, pos, Next::Decode(stored(4, Vec::new())));
        assert_eq!(new, back, "{pos:?}");
        let expected: Vec<u8> = land
            .column_biomes(pos.x, pos.z)
            .iter()
            .map(|b| b.0 + 1)
            .collect();
        assert_eq!(new.columns(), expected, "{pos:?}");
        mixed += usize::from(new.heap_bytes() > 0);
        let unnamed = biomes(&generator, pos, Next::Generate);
        assert_eq!(unnamed, game_protocol::ChunkBiomes::default());
    }
    assert!(mixed > 0, "no border among them: the test says nothing");
}
