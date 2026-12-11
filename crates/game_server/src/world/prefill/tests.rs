//! Prefilling writes the cylinder as checkpoints that load back as the generated chunks, and
//! never overwrites a saved chunk. A real world folder and database in a temporary folder.

use std::path::{Path, PathBuf};

use super::*;
use crate::config::ServerConfig;
use crate::world::acquire::{Acquired, acquire_blocking};
use crate::world::{OpenedStore, open_world_database};
use crate::{load_core_pack, open_world};

/// A fresh worlds folder, removed when dropped (after the world, which holds its lock).
struct TempWorlds(PathBuf);

impl TempWorlds {
    fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("voxel-prefill-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Self(dir)
    }

    fn open(&self) -> (OpenedStore, WorldGenerator) {
        let dir = self.0.display().to_string();
        let env = move |name: &str| (name == crate::env::WORLDS_DIR).then(|| dir.clone());
        let config = ServerConfig::from_env(&env).unwrap().config;
        let (registry, pack) = load_core_pack(Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../content"
        )))
        .unwrap();
        let opened = open_world(&config, &registry, &pack).unwrap();
        let store = open_world_database(&config, opened, &registry).unwrap();
        let world = &store.world;
        let generator =
            WorldGenerator::new(world.meta.seed, &world.worldgen, &world.registry).unwrap();
        (store, generator)
    }
}

impl Drop for TempWorlds {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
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
    let worlds = TempWorlds::new("written");
    let (mut store, generator) = worlds.open();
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
    let block_count = store.world.registry.len();
    for pos in cylinder(done.centre, 2, 1) {
        match acquire_blocking(pos, Some(&store.world.loads.0), &never, block_count) {
            Acquired::Loaded(chunk, WorldToClient::ChunkData { revision, .. }, 0) => {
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
    let worlds = TempWorlds::new("edited");
    let (mut store, generator) = worlds.open();
    let centre = spawn_feet(&generator).block().chunk();
    let blob = ChunkBlob::from_payload(&game_protocol::ChunkPayload::Uniform(game_voxel::BlockId(
        3,
    )))
    .unwrap();
    let key = ChunkKey::of(centre).unwrap();
    store
        .world
        .database
        .0
        .call_blocking(Request::CommitTick(TickBatch {
            edits: Vec::new(),
            checkpoints: vec![Checkpoint {
                chunk: key,
                revision: ChunkRevision(3),
                blob: blob.clone(),
            }],
            ..Default::default()
        }))
        .unwrap();
    store
        .world
        .database
        .0
        .call_blocking(Request::CommitTick(TickBatch {
            edits: vec![game_persistence::JournalEdit {
                chunk: key,
                revision: ChunkRevision(4),
                local: game_voxel::LocalPos::new(1, 2, 3).unwrap(),
                block: game_voxel::BlockId(5),
            }],
            checkpoints: Vec::new(),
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
    let worlds = TempWorlds::new("corrupt");
    let (mut store, generator) = worlds.open();
    let centre = spawn_feet(&generator).block().chunk();
    let beside = ChunkPos::new(centre.x + 1, centre.y, centre.z);
    store
        .world
        .database
        .0
        .call_blocking(Request::CommitTick(TickBatch {
            edits: vec![game_persistence::JournalEdit {
                chunk: ChunkKey::of(beside).unwrap(),
                revision: ChunkRevision(1),
                local: game_voxel::LocalPos::new(0, 0, 0).unwrap(),
                block: game_voxel::BlockId(5),
            }],
            checkpoints: Vec::new(),
            ..Default::default()
        }))
        .unwrap();
    assert!(prefill_world(&mut store.world, generator, 1, 0, 2).is_err());
    // Nothing written: the spawn chunk is still absent.
    let key = ChunkKey::of(centre).unwrap();
    assert_eq!(store.world.loads.0.load_blocking(key).unwrap(), None);
    store.closer.close().unwrap();
}
