//! Prefilling writes the cylinder as checkpoints that load back as the generated chunks, and
//! never overwrites a saved chunk. A real world folder and database in a temporary folder.

use game_persistence::JournalEdit;
use game_protocol::WorldToClient;
use game_voxel::{BlockId, ChunkRevision, LocalPos};

use super::*;
use crate::open_world;
use crate::test_support::{TempDir, shipped_content, uniform_checkpoint, worlds_config};
use crate::world::acquire::{Acquired, SavedBlocks, acquire_blocking};
use crate::world::{OpenedStore, open_world_database};

/// Opens (or creates) the default world in `worlds` with the shipped packs, and its generator.
fn open(worlds: &TempDir) -> (OpenedStore, WorldGenerator) {
    let config = worlds_config(&worlds.0);
    let (registry, pack) = shipped_content();
    let opened = open_world(&config, &registry, &pack).unwrap();
    let store = open_world_database(&config, opened, &registry).unwrap();
    let world = &store.world;
    let generator = WorldGenerator::new(world.meta.seed, &world.worldgen, &world.registry).unwrap();
    (store, generator)
}

#[test]
fn the_cylinder_is_round_and_bounded() {
    let centre = ChunkPos::new(0, 0, 0);
    // Radius 2: the 13 columns within 2 (5 × 5 minus the 4 corners and the 8 at distance √5).
    let flat = cylinder(centre, 2, 0);
    assert_eq!(flat.len(), 13);
    assert!(flat.contains(&ChunkPos::new(2, 0, 0)));
    assert!(!flat.contains(&ChunkPos::new(2, 0, 1)));
    assert_eq!(cylinder(centre, 2, 1).len(), 39);
    // Out of the world: dropped. Chunks reach y = 15 (`WORLD_MAX_Y` 512 blocks): around
    // y = 15, only the layers 14 and 15 stay.
    let top = cylinder(ChunkPos::new(0, 15, 0), 2, 1);
    assert_eq!(top.len(), 26);
    assert!(top.iter().all(|pos| pos.is_in_world() && pos.y <= 15));
    // Absurd sizes are clamped, never an overflow.
    assert!(cylinder(centre, i32::MAX, i32::MAX).len() <= 2 * 64 * 64 * 4 * 65);
}

/// The cylinder is written as checkpoints that load back as exactly the generated chunks
/// (no generator call), and a second prefill writes nothing: it never overwrites a save.
#[test]
fn a_prefilled_world_loads_its_generated_chunks_and_is_never_overwritten() {
    let worlds = TempDir::new("prefill", "written");
    let (mut store, generator) = open(&worlds);
    let reference = ChunkGenerator::new(Arc::new(
        WorldGenerator::new(
            store.world.meta.seed,
            &store.world.worldgen,
            &store.world.registry,
        )
        .unwrap(),
    ));
    let done = prefill_world(&mut store.world, generator, 2, 1, 3).unwrap();
    assert_eq!(done.chunks, 39);
    assert_eq!((done.written, done.kept), (39, 0));

    // Every chunk loads back, never generated, equal to what the generator makes.
    let never = ChunkGenerator::from_fn(|pos| panic!("generated {pos:?}"));
    let saved = SavedBlocks::of(std::sync::Arc::new(store.world.registry.clone()));
    for pos in cylinder(done.centre, 2, 1) {
        match acquire_blocking(pos, Some(&store.world.loads.0), &never, &saved) {
            Acquired::Loaded {
                chunk,
                message: WorldToClient::ChunkData { revision, .. },
                journal_rows: 0,
                ..
            } => {
                assert_eq!(revision, ChunkRevision(0));
                let (expected, _) = generate(&reference, pos).unwrap();
                assert_eq!(chunk, expected, "{pos:?}");
            }
            _ => panic!("{pos:?} was not loaded from the prefilled world"),
        }
    }

    // Again: every chunk is kept, none written.
    let world = &store.world;
    let generator = WorldGenerator::new(world.meta.seed, &world.worldgen, &world.registry).unwrap();
    let again = prefill_world(&mut store.world, generator, 2, 1, 2).unwrap();
    assert_eq!((again.written, again.kept), (0, 39));
    store.closer.close().unwrap();
}

/// A chunk the world already saved (edited: a checkpoint at revision 3 and a journal row at
/// revision 4) is left exactly as it was: bytes, revision and journal.
#[test]
fn an_edited_saved_chunk_is_left_intact() {
    let worlds = TempDir::new("prefill", "edited");
    let (mut store, generator) = open(&worlds);
    let centre = spawn_feet(&generator).block().chunk();
    let key = ChunkKey::of(centre).unwrap();
    store
        .world
        .database
        .0
        .call_blocking(Request::CommitTick(TickBatch {
            checkpoints: vec![uniform_checkpoint(centre, ChunkRevision(3), BlockId(3))],
            ..Default::default()
        }))
        .unwrap();
    store
        .world
        .database
        .0
        .call_blocking(Request::CommitTick(TickBatch {
            edits: vec![JournalEdit {
                chunk: key,
                revision: ChunkRevision(4),
                local: LocalPos::new(1, 2, 3).unwrap(),
                block: BlockId(5),
                second: BlockId::AIR,
                fluid: BlockId::AIR,
            }],
            ..Default::default()
        }))
        .unwrap();
    let before = store.world.loads.0.load_blocking(key).unwrap();
    let done = prefill_world(&mut store.world, generator, 1, 0, 2).unwrap();
    assert_eq!((done.written, done.kept), (done.chunks - 1, 1));
    let after = store.world.loads.0.load_blocking(key).unwrap();
    assert_eq!(after, before);
    let after = after.unwrap();
    assert_eq!(after.revision, ChunkRevision(3));
    assert_eq!(after.edits.len(), 1);
    store.closer.close().unwrap();
}

/// A chunk the database cannot read (journal rows without a checkpoint) stops the prefill
/// before anything is written: writing a checkpoint there would erase the evidence and put
/// fresh terrain where saved work was.
#[test]
fn an_unreadable_chunk_stops_the_prefill_before_any_write() {
    let worlds = TempDir::new("prefill", "corrupt");
    let (mut store, generator) = open(&worlds);
    let centre = spawn_feet(&generator).block().chunk();
    let beside = centre.offset(1, 0, 0);
    store
        .world
        .database
        .0
        .call_blocking(Request::CommitTick(TickBatch {
            edits: vec![JournalEdit {
                chunk: ChunkKey::of(beside).unwrap(),
                revision: ChunkRevision(1),
                local: LocalPos::new(0, 0, 0).unwrap(),
                block: BlockId(5),
                second: BlockId::AIR,
                fluid: BlockId::AIR,
            }],
            ..Default::default()
        }))
        .unwrap();
    assert!(prefill_world(&mut store.world, generator, 1, 0, 2).is_err());
    // Nothing written: the spawn chunk is still absent.
    let key = ChunkKey::of(centre).unwrap();
    assert_eq!(store.world.loads.0.load_blocking(key).unwrap(), None);
    store.closer.close().unwrap();
}
