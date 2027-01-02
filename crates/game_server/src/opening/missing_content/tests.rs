//! Missing content on real worlds (ADR 0037, "Crash points" of the research report): refused
//! without consent or with another set's token, nothing written; removed after a backup;
//! resumed from its marker; mixed cells; journals over clean checkpoints; a pack back; small
//! batches.

mod refused;
mod resumed;

use std::fs;
use std::path::PathBuf;

use game_persistence::{
    Checkpoint, ChunkKey, JournalEdit, Outcome, RealmId, Request, SkyRow, SkyWrite, TickBatch,
    WorldProbe,
};
use game_voxel::{BlockId, ChunkPos, ChunkRevision, ChunkStorage, LocalPos, chunk::ColumnMask};

use super::marker::{REMOVED_FORMAT, removed_text};
use super::*;
use crate::open_world;
use crate::opening::database::LoadedWorld;
use crate::test_support::{TempDir, shipped_content, worlds_config};
use crate::world::acquire::{Replayed, replay};
use crate::world::save::checkpoint_from;
use crate::world::{ChunkCells, chunk_data_at};

pub(crate) const EXTRAS: [&str; 2] = ["aaa.ron", "zzz.ron"];

/// The shipped blocks, plus `extra` ones in the game pack (`mossholm_survival:<stem>`).
pub(crate) fn content(extra: &[&str]) -> BlockRegistry {
    let mut files: Vec<(String, String)> = game_content::test_support::GAME_BLOCK_FILES
        .iter()
        .map(|(file, src)| ((*file).to_owned(), (*src).to_owned()))
        .collect();
    files.extend(
        extra
            .iter()
            .map(|file| ((*file).to_owned(), "(color: (1, 2, 3))".to_owned())),
    );
    files.sort();
    game_content::test_support::shipped_with(&files)
        .unwrap()
        .registry
}

pub(crate) fn opened(worlds: &TempDir) -> OpenedWorld {
    let (pack_registry, pack) = shipped_content();
    open_world(
        &worlds_config(&worlds.0).world_to_open(),
        &pack_registry,
        &pack,
    )
    .unwrap()
}

pub(crate) fn store(
    worlds: &TempDir,
    content: &BlockRegistry,
    consent: Option<&ConsentToken>,
) -> Result<OpenedStore, MissingContentError> {
    open_world_store(
        &worlds_config(&worlds.0).world_store_settings(),
        opened(worlds),
        content,
        consent,
    )
}

pub(crate) fn pos(x: i32) -> ChunkPos {
    ChunkPos::new(x, 0, 3)
}

pub(crate) fn key(x: i32) -> ChunkKey {
    ChunkKey::main(pos(x)).unwrap()
}

pub(crate) fn local(index: u16) -> LocalPos {
    LocalPos::from_index(index).unwrap()
}

pub(crate) fn checkpoint(
    x: i32,
    blocks: &ChunkStorage,
    parts: Option<&ChunkStorage>,
    revision: u32,
) -> Checkpoint {
    let mut blocks = blocks.clone();
    blocks.compact();
    let parts = parts.map(|parts| {
        let mut parts = parts.clone();
        parts.compact();
        parts
    });
    let cells = ChunkCells {
        parts,
        ..blocks.into()
    };
    let message = chunk_data_at(pos(x), &cells, ChunkRevision(revision)).unwrap();
    checkpoint_from(RealmId::MAIN, &message).unwrap()
}

pub(crate) fn commit(world: &mut LoadedWorld, batch: TickBatch) {
    assert!(matches!(
        world.database.0.call_blocking(Request::CommitTick(batch)),
        Ok(Outcome::TickCommitted(_))
    ));
}

/// A chunk read back: both layers replayed, its revision, its journal rows.
fn read(world: &LoadedWorld, x: i32) -> (ChunkStorage, Option<ChunkStorage>, u32, usize) {
    let stored = world.loads.0.load_blocking(key(x)).unwrap().unwrap();
    let rows = stored.edits.len();
    let Replayed { cells, revision } = replay(&stored).unwrap();
    (cells.blocks, cells.parts, revision.0, rows)
}

/// A world made with the extra blocks: chunk 0 holds `aaa` in cell 1 and stone in cell 2,
/// chunk 1 holds stone only, chunk 2 a clean checkpoint and a journal row writing `zzz`.
/// Returns the ids of `aaa`, `zzz` and stone.
pub(crate) fn world_with_extras(worlds: &TempDir) -> (BlockId, BlockId, BlockId) {
    let with = content(&EXTRAS);
    let OpenedStore { mut world, closer } = store(worlds, &with, None).unwrap();
    let id = |name: &str| world.registry.id_of(name).unwrap();
    let (aaa, zzz, stone) = (
        id("mossholm_survival:aaa"),
        id("mossholm_survival:zzz"),
        id("mossholm_survival:stone"),
    );
    let mut chunk0 = ChunkStorage::default();
    chunk0.set(local(1), aaa);
    chunk0.set(local(2), stone);
    let mut chunk1 = ChunkStorage::default();
    chunk1.set(local(1), stone);
    commit(
        &mut world,
        TickBatch {
            checkpoints: vec![
                checkpoint(0, &chunk0, None, 1),
                checkpoint(1, &chunk1, None, 1),
                checkpoint(2, &chunk1, None, 1),
            ],
            ..TickBatch::default()
        },
    );
    commit(
        &mut world,
        TickBatch {
            edits: vec![JournalEdit {
                chunk: key(2),
                revision: ChunkRevision(2),
                local: local(9),
                block: zzz,
                second: BlockId::AIR,
                fluid: BlockId::AIR,
            }],
            ..TickBatch::default()
        },
    );
    drop(world);
    closer.close().unwrap();
    (aaa, zzz, stone)
}

fn removed(removals: u64, ids: &[BlockId]) -> Removed {
    Removed {
        format: REMOVED_FORMAT,
        removals,
        ids: ids.iter().map(|id| id.0).collect(),
    }
}

pub(crate) fn database_bytes(worlds: &TempDir) -> Vec<u8> {
    fs::read(worlds.0.join("default").join(DATABASE_FILE)).unwrap()
}

pub(crate) fn backups(worlds: &TempDir) -> Vec<PathBuf> {
    match fs::read_dir(worlds.0.join("default").join(BACKUPS_DIR)) {
        Ok(entries) => {
            let mut found: Vec<PathBuf> = entries.map(|e| e.unwrap().path()).collect();
            found.sort();
            found
        }
        Err(_) => Vec::new(),
    }
}

#[test]
fn a_world_with_missing_content_does_not_open_without_its_token_and_nothing_is_written() {
    let worlds = TempDir::new("missing", "refused");
    world_with_extras(&worlds);
    let before = database_bytes(&worlds);
    let core = content(&[]);

    let refused = store(&worlds, &core, None).unwrap_err();
    let (missing, token) = refused.needs_consent_for().unwrap();
    let (missing, token) = (missing.clone(), token.clone());
    assert_eq!(
        missing.block_names(),
        ["mossholm_survival:aaa", "mossholm_survival:zzz"]
    );
    let text = refused.to_string();
    assert!(
        text.contains("mossholm_survival:aaa") && text.contains(token.as_str()),
        "{text}"
    );

    // Another set's token: refused too.
    let other = ConsentToken::parse("0123456789ab").unwrap();
    let wrong = store(&worlds, &core, Some(&other)).unwrap_err();
    assert!(matches!(wrong, MissingContentError::WrongToken { .. }));

    assert_eq!(database_bytes(&worlds), before, "nothing written");
    assert!(backups(&worlds).is_empty(), "no backup");
    // The world still opens with its packs, unchanged.
    let OpenedStore { world, closer } = store(&worlds, &content(&EXTRAS), None).unwrap();
    assert_eq!(
        read(&world, 0).0.get(local(1)),
        world.registry.id_of("mossholm_survival:aaa").unwrap()
    );
    drop(world);
    closer.close().unwrap();
}

/// ADR 0047: a lost pack's fluids are removed as its blocks are, a chunk holding
/// nothing else of it included, the blocks beside them kept; `world-check` counts them.
#[test]
fn a_lost_packs_fluids_are_counted_then_removed() {
    let worlds = TempDir::new("missing", "fluids");
    let (aaa, zzz, stone) = world_with_extras(&worlds);
    let OpenedStore { mut world, closer } = store(&worlds, &content(&EXTRAS), None).unwrap();
    let mut blocks = ChunkStorage::default();
    blocks.set(local(1), stone);
    let mut wet = checkpoint(3, &blocks, None, 1);
    let mut fluids = ChunkStorage::default();
    fluids.set(local(5), aaa);
    fluids.set(local(6), zzz);
    // Another fluid of the world stays (any id kept: only the lost ones are judged).
    fluids.set(local(7), stone);
    let layer = ChunkCells::from(fluids);
    let as_blocks = chunk_data_at(pos(3), &layer, ChunkRevision(1)).unwrap();
    wet.fluids = Some(checkpoint_from(RealmId::MAIN, &as_blocks).unwrap().blob);
    commit(
        &mut world,
        TickBatch {
            checkpoints: vec![wet],
            ..TickBatch::default()
        },
    );
    drop(world);
    closer.close().unwrap();

    let core = content(&[]);
    let check = crate::opening::check_world(&worlds.0.join("default"), &core).unwrap();
    assert_eq!(check.cells.get(&aaa), Some(&(2, 2)), "a block and a fluid");
    let token = check.token.unwrap();
    let OpenedStore { world, closer } = store(&worlds, &core, Some(&token)).unwrap();
    let stored = world.loads.0.load_blocking(key(3)).unwrap().unwrap();
    let Replayed { cells, revision } = replay(&stored).unwrap();
    assert_eq!((cells.blocks.get(local(1)), revision.0), (stone, 2));
    let fluids = cells.fluids.unwrap();
    let left: Vec<_> = [5, 6, 7].map(|index| fluids.get(local(index))).into();
    assert_eq!(left, [BlockId::AIR, BlockId::AIR, stone]);
    drop(world);
    closer.close().unwrap();
}

/// Failed before: a rewritten chunk kept its stored sky, so the ground under a roof
/// of removed blocks stayed dark until the roof's own chunk was loaded. What still stands in
/// the chunk goes on shading it.
#[test]
fn the_ground_under_a_removed_roof_is_in_the_sun_again() {
    let worlds = TempDir::new("missing", "sky");
    world_with_extras(&worlds);
    let columns = |xs: &[u16]| {
        let mut mask = ColumnMask::EMPTY;
        for &x in xs {
            mask.insert(x, 0);
        }
        mask
    };
    let row = |blocked: &[u16], generated: &[u16]| {
        Some(SkyRow {
            columns: columns(blocked),
            generated: columns(generated),
        })
    };
    let OpenedStore { mut world, closer } = store(&worlds, &content(&EXTRAS), None).unwrap();
    let written = [
        // A block that stays beside a lost one, a chunk without a lost one, and a lost one alone
        // over what was generated.
        (0, row(&[1, 2], &[])),
        (1, row(&[1], &[])),
        (2, row(&[1, 9], &[1])),
    ];
    commit(
        &mut world,
        TickBatch {
            sky: written
                .iter()
                .map(|&(x, row)| SkyWrite { chunk: key(x), row })
                .collect(),
            ..TickBatch::default()
        },
    );
    drop(world);
    closer.close().unwrap();

    let core = content(&[]);
    let refused = store(&worlds, &core, None).unwrap_err();
    let token = refused.needs_consent_for().unwrap().1;
    let OpenedStore { world, closer } = store(&worlds, &core, Some(token)).unwrap();
    let sky = |x| {
        let rows = world.loads.0.load_sky_blocking(key(x)).unwrap();
        rows.into_iter()
            .find_map(|(chunk, row)| (chunk == key(x)).then_some(row))
    };
    assert_eq!(sky(0), row(&[2], &[]));
    assert_eq!(sky(1), row(&[1], &[]), "never rewritten");
    assert_eq!(sky(2), None, "as generated again");
    drop(world);
    closer.close().unwrap();
}

#[test]
fn with_its_token_the_blocks_become_air_after_a_verified_backup() {
    let worlds = TempDir::new("missing", "removed");
    let (aaa, zzz, stone) = world_with_extras(&worlds);
    let core = content(&[]);
    let token = store(&worlds, &core, None)
        .unwrap_err()
        .needs_consent_for()
        .unwrap()
        .1
        .clone();

    let OpenedStore { mut world, closer } = store(&worlds, &core, Some(&token)).unwrap();
    // Chunk 0: aaa gone, stone kept, at its next revision, no journal.
    let (blocks, parts, revision, rows) = read(&world, 0);
    assert_eq!(
        (blocks.get(local(1)), blocks.get(local(2))),
        (BlockId::AIR, stone)
    );
    assert_eq!((parts, revision, rows), (None, 2, 0));
    // Chunk 1 never held one: never written.
    assert_eq!(read(&world, 1).2, 1);
    // Chunk 2: its journal wrote zzz over a clean checkpoint: collapsed into a checkpoint.
    let (blocks, _, revision, rows) = read(&world, 2);
    assert_eq!((blocks.get(local(9)), revision, rows), (BlockId::AIR, 3, 0));
    assert_eq!(
        world
            .database
            .0
            .meta_blocking(MetaKey::RemovedBlocks)
            .unwrap(),
        Some(removed_text(&removed(1, &[aaa, zzz])))
    );
    assert_eq!(
        world
            .database
            .0
            .meta_blocking(MetaKey::ContentRemoval)
            .unwrap(),
        None
    );
    drop(world);
    closer.close().unwrap();

    // One backup, finished, holding the world as it was.
    let found = backups(&worlds);
    assert_eq!(found.len(), 1);
    let folder = &found[0];
    assert!(folder.to_string_lossy().ends_with("-missing-content"));
    for file in [DATABASE_FILE, WORLD_FILE, "backup.ron"] {
        assert!(folder.join(file).is_file(), "{file}");
    }
    let manifest = fs::read_to_string(folder.join("backup.ron")).unwrap();
    assert!(manifest.contains("\"mossholm_survival:aaa\""), "{manifest}");
    let mut copy = WorldProbe::open(&folder.join(DATABASE_FILE))
        .unwrap()
        .unwrap();
    assert!(
        copy.block_names()
            .unwrap()
            .iter()
            .any(|row| row.name == "mossholm_survival:aaa")
    );
    copy.close().unwrap();

    // Opened again without the packs: nothing missing any more, no token needed.
    let OpenedStore { world, closer } = store(&worlds, &core, None).unwrap();
    drop(world);
    closer.close().unwrap();
    assert_eq!(backups(&worlds).len(), 1);
}

/// A removal goes through every realm (ADR 0109), and a cleaned chunk goes back where it was: never over the one
/// at the same place of the main realm.
#[test]
fn a_chunk_of_another_realm_is_cleaned_where_it_is() {
    let worlds = TempDir::new("missing", "realms");
    world_with_extras(&worlds);
    let elsewhere = ChunkKey::of(RealmId::new(1).unwrap(), pos(0)).unwrap();
    let with = content(&EXTRAS);
    let OpenedStore { mut world, closer } = store(&worlds, &with, None).unwrap();
    let id = |name: &str| world.registry.id_of(name).unwrap();
    let (zzz, stone) = (id("mossholm_survival:zzz"), id("mossholm_survival:stone"));
    let mut chunk = ChunkStorage::default();
    chunk.set(local(1), zzz);
    chunk.set(local(3), stone);
    let there = Checkpoint {
        chunk: elsewhere,
        ..checkpoint(0, &chunk, None, 7)
    };
    commit(
        &mut world,
        TickBatch {
            checkpoints: vec![there],
            ..TickBatch::default()
        },
    );
    drop(world);
    closer.close().unwrap();

    let core = content(&[]);
    let token = store(&worlds, &core, None)
        .unwrap_err()
        .needs_consent_for()
        .unwrap()
        .1
        .clone();
    let OpenedStore { world, closer } = store(&worlds, &core, Some(&token)).unwrap();
    let cells = |blocks: &ChunkStorage| [1, 2, 3].map(|cell| blocks.get(local(cell)));
    let (main, _, revision, _) = read(&world, 0);
    assert_eq!(
        (cells(&main), revision),
        ([BlockId::AIR, stone, BlockId::AIR], 2)
    );
    let stored = world.loads.0.load_blocking(elsewhere).unwrap().unwrap();
    let Replayed {
        cells: other,
        revision,
    } = replay(&stored).unwrap();
    assert_eq!(
        (cells(&other.blocks), revision.0),
        ([BlockId::AIR, BlockId::AIR, stone], 8)
    );
    drop(world);
    closer.close().unwrap();
}

/// A mixed cell keeps the half that remains, in its one form: a missing first half lets the
/// second become the single block, a missing second half leaves the first, both leave air.
#[test]
fn a_mixed_cell_keeps_the_half_that_remains() {
    let worlds = TempDir::new("missing", "mixed");
    let with = content(&EXTRAS);
    let OpenedStore { mut world, closer } = store(&worlds, &with, None).unwrap();
    let id = |name: &str| world.registry.id_of(name).unwrap();
    let (aaa, zzz, stone) = (
        id("mossholm_survival:aaa"),
        id("mossholm_survival:zzz"),
        id("mossholm_survival:stone"),
    );
    let mut blocks = ChunkStorage::default();
    let mut parts = ChunkStorage::default();
    for (cell, first, second) in [
        (1, aaa, stone),
        (2, stone, aaa),
        (3, aaa, zzz),
        (4, stone, stone),
    ] {
        blocks.set(local(cell), first);
        parts.set(local(cell), second);
    }
    commit(
        &mut world,
        TickBatch {
            checkpoints: vec![checkpoint(0, &blocks, Some(&parts), 1)],
            ..TickBatch::default()
        },
    );
    drop(world);
    closer.close().unwrap();

    let core = content(&[]);
    let token = store(&worlds, &core, None)
        .unwrap_err()
        .needs_consent_for()
        .unwrap()
        .1
        .clone();
    let OpenedStore { world, closer } = store(&worlds, &core, Some(&token)).unwrap();
    let (blocks, parts, _, _) = read(&world, 0);
    let cell = |i| {
        (
            blocks.get(local(i)),
            parts.as_ref().map_or(BlockId::AIR, |p| p.get(local(i))),
        )
    };
    assert_eq!(cell(1), (stone, BlockId::AIR));
    assert_eq!(cell(2), (stone, BlockId::AIR));
    assert_eq!(cell(3), (BlockId::AIR, BlockId::AIR));
    assert_eq!(cell(4), (stone, stone));
    drop(world);
    closer.close().unwrap();
}

/// Batches of one chunk each: the cursor moves through every one, the result is the same.
#[test]
fn small_batches_remove_the_same_blocks() {
    let worlds = TempDir::new("missing", "batches");
    let (_, _, stone) = world_with_extras(&worlds);
    let core = content(&[]);
    let token = store(&worlds, &core, None)
        .unwrap_err()
        .needs_consent_for()
        .unwrap()
        .1
        .clone();
    let world = opened(&worlds);
    let plan = check_missing_content(&world, &core, Some(&token)).unwrap();
    let OpenedStore { mut world, closer } = open_world_database(
        &worlds_config(&worlds.0).world_store_settings(),
        world,
        &core,
    )
    .unwrap();
    let report = apply_removal(plan, &mut world, 1).unwrap();
    assert_eq!(
        report,
        RemovalReport {
            chunks_rewritten: 2,
            cells_removed: 2,
            chunks_skipped: 0
        }
    );
    let blocks = read(&world, 0).0;
    assert_eq!(
        (blocks.get(local(1)), blocks.get(local(2))),
        (BlockId::AIR, stone)
    );
    assert_eq!(
        world
            .database
            .0
            .meta_blocking(MetaKey::ContentRemoval)
            .unwrap(),
        None
    );
    drop(world);
    closer.close().unwrap();
}

/// Runs `statements` on the world database from a connection of its own.
fn sql(worlds: &TempDir, statements: &[&'static str]) {
    use sqlx::Connection as _;
    let path = worlds.0.join("default").join(DATABASE_FILE);
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(async {
            let mut connection = sqlx::sqlite::SqliteConnection::connect_with(
                &sqlx::sqlite::SqliteConnectOptions::new().filename(&path),
            )
            .await
            .unwrap();
            for statement in statements {
                sqlx::query(*statement)
                    .execute(&mut connection)
                    .await
                    .unwrap();
            }
            connection.close().await.unwrap();
        });
}

/// What the world list shows: complete, missing with the server's token, interrupted.
#[test]
fn the_list_status_says_what_playing_the_world_would_ask() {
    let worlds = TempDir::new("missing", "status");
    let dir = worlds.0.join("default");
    let core = content(&[]);
    assert_eq!(
        content_status(&worlds.0.join("never"), &core).unwrap(),
        ContentStatus::Complete
    );
    world_with_extras(&worlds);
    let before = database_bytes(&worlds);
    assert_eq!(
        content_status(&dir, &content(&EXTRAS)).unwrap(),
        ContentStatus::Complete
    );
    let ContentStatus::Missing { missing, token } = content_status(&dir, &core).unwrap() else {
        panic!("missing content")
    };
    assert_eq!(
        missing.block_names(),
        ["mossholm_survival:aaa", "mossholm_survival:zzz"]
    );
    let asked = store(&worlds, &core, None).unwrap_err();
    assert_eq!(asked.needs_consent_for().unwrap().1, &token);
    assert_eq!(database_bytes(&worlds), before, "nothing written");

    // Interrupted right after its marker: shown as such.
    let world = opened(&worlds);
    let RemovalPlan(Plan::Remove { marker, .. }) =
        check_missing_content(&world, &core, Some(&token)).unwrap()
    else {
        panic!("a removal")
    };
    let OpenedStore { mut world, closer } = open_world_database(
        &worlds_config(&worlds.0).world_store_settings(),
        world,
        &core,
    )
    .unwrap();
    world
        .database
        .0
        .set_meta_blocking(MetaKey::ContentRemoval, marker_text(&marker))
        .unwrap();
    drop(world);
    closer.close().unwrap();
    assert_eq!(
        content_status(&dir, &core).unwrap(),
        ContentStatus::RemovalInterrupted
    );
}
