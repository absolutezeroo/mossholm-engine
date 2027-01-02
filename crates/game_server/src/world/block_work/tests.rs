//! What blocks are at: taken in with a chunk, followed through the changes of its cells.

use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_voxel::ChunkRevision;

use super::*;
use crate::world::ChunkSaves;
use game_persistence::RealmId;

const AT: BlockPos = BlockPos::new(1, 2, 3);

fn registry() -> BlockRegistry {
    game_content::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            ("works.ron", "(color: (1, 1, 1))"),
            ("other.ron", "(color: (2, 2, 2))"),
        ],
    )
    .unwrap()
}

fn id(registry: &BlockRegistry, name: &str) -> BlockId {
    registry.id_of(name).unwrap()
}

fn work(done: u64) -> WorkRecord {
    WorkRecord {
        recipe: "ns:made".to_owned(),
        done,
        ..WorkRecord::default()
    }
}

fn world(block: BlockId) -> VoxelWorld {
    let mut world = VoxelWorld::default();
    world.insert_chunk(AT.chunk(), ChunkStorage::Uniform(block));
    world
}

/// What a chunk saved with the block `saved_as` everywhere reads back for `AT`.
fn stored(saved_as: BlockId) -> LoadedWork {
    let stored = StoredWork {
        cells: vec![(AT.split().1, work(5))],
        unreadable: 0,
    };
    LoadedWork::read(stored, &ChunkStorage::Uniform(saved_as))
}

/// What `saves`' next batch says of `AT`: `None` for nothing.
fn written(saves: &ChunkSaves) -> Option<Option<WorkRecord>> {
    saves
        .of(RealmId::MAIN)
        .pending_work()
        .get(&AT.split())
        .cloned()
}

#[test]
fn a_chunk_brings_the_work_of_its_blocks_and_drops_that_of_one_that_changed() {
    let registry = registry();
    let (works, other) = (
        id(&registry, "mossholm:works"),
        id(&registry, "mossholm:other"),
    );
    let mut saves = ChunkSaves::default();
    let mut kept = BlockWork::default();
    kept.arrived(
        AT.chunk(),
        stored(works),
        &world(works),
        &registry,
        &mut saves.of_mut(RealmId::MAIN),
    );
    assert_eq!(kept.get(AT), Some(&work(5)));
    assert_eq!(kept.take_arrived(), [AT]);
    assert_eq!(kept.take_arrived(), []);
    assert_eq!(written(&saves), None, "nothing to write");
    kept.unloaded(AT.chunk());
    assert_eq!((kept.take_left(), kept.take_left()), (vec![AT], Vec::new()));
    assert_eq!(kept.get(AT), None);
    assert_eq!(written(&saves), None, "its row stays as it is");

    kept.arrived(
        AT.chunk(),
        stored(works),
        &world(other),
        &registry,
        &mut saves.of_mut(RealmId::MAIN),
    );
    assert_eq!(kept.get(AT), None);
    assert_eq!(kept.take_arrived(), []);
    assert_eq!(written(&saves), Some(None));
}

#[test]
fn only_a_change_of_type_takes_the_work_away() {
    let registry = registry();
    let works = id(&registry, "mossholm:works");
    let kind = registry.block_type(works).unwrap();
    let mut saves = ChunkSaves::default();
    let mut kept = BlockWork::default();
    kept.set(AT, kind, work(1), &mut saves.of_mut(RealmId::MAIN));
    assert_eq!(written(&saves), Some(Some(work(1))));
    let record = |block| EditRecord {
        pos: AT,
        revision: ChunkRevision(1),
        block,
        second: BlockId::AIR,
        fluid: BlockId::AIR,
    };
    kept.follow(
        &[record(works)],
        &registry,
        &mut saves.of_mut(RealmId::MAIN),
    );
    assert_eq!(kept.get(AT), Some(&work(1)));
    // Another block came and went in one frame: what was there is gone all the same.
    kept.follow(
        &[record(BlockId::AIR), record(works)],
        &registry,
        &mut saves.of_mut(RealmId::MAIN),
    );
    assert_eq!(kept.get(AT), None);
    assert_eq!(written(&saves), Some(None));
}

#[test]
fn what_is_at_nothing_writes_nothing() {
    let mut saves = ChunkSaves::default();
    BlockWork::default().clear(AT, &mut saves.of_mut(RealmId::MAIN));
    assert_eq!(written(&saves), None);
}
