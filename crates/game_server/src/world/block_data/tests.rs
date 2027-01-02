//! What blocks keep: taken in with a chunk, followed through the changes of its cells.

use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use std::collections::BTreeSet;

use game_voxel::registry::BlockType;
use game_voxel::{BlockId, ChunkRevision, ChunkStorage};

use super::*;
use crate::mechanisms::BlocksKeeping;
use crate::world::ChunkSaves;
use game_persistence::RealmId;

const AT: BlockPos = BlockPos::new(1, 2, 3);
const BESIDE: BlockPos = BlockPos::new(2, 2, 3);

/// Air, a block that keeps data, another that does, and one that does not.
fn registry() -> BlockRegistry {
    const KEEPER: &str = "(color: (1, 1, 1), components: [keeps_data, push(reaction: stays)])";
    game_content::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            ("keeper.ron", KEEPER),
            ("other.ron", KEEPER),
            ("plain.ron", "(color: (2, 2, 2))"),
        ],
    )
    .unwrap()
}

fn keeping() -> BlocksKeeping {
    BlocksKeeping(Arc::new(BTreeSet::from([
        "mossholm:keeper".to_owned(),
        "mossholm:other".to_owned(),
    ])))
}

fn kind_at(world: &VoxelWorld, registry: &BlockRegistry) -> BlockType {
    let block = world.cell(AT).unwrap().first;
    keeping().kind_of(registry, block).unwrap()
}

fn id(registry: &BlockRegistry, name: &str) -> BlockId {
    registry.id_of(name).unwrap()
}

/// The chunk of [`AT`], full of `block`.
fn world(block: BlockId) -> VoxelWorld {
    let mut world = VoxelWorld::default();
    world.insert_chunk(AT.chunk(), ChunkStorage::Uniform(block));
    world
}

fn record(pos: BlockPos, block: BlockId) -> EditRecord {
    EditRecord {
        pos,
        revision: ChunkRevision(1),
        block,
        second: BlockId::AIR,
        fluid: BlockId::AIR,
    }
}

/// What a chunk saved with the block `saved_as` everywhere reads back for `AT`.
fn stored(saved_as: BlockId, bytes: &[u8]) -> LoadedData {
    let stored = StoredCellData {
        cells: vec![(AT.split().1, bytes.to_vec())],
        unreadable: 0,
    };
    LoadedData::read(stored, &ChunkStorage::Uniform(saved_as))
}

/// The data of `AT` in `saves`' next batch: `None` when it says nothing of the cell.
fn written(saves: &ChunkSaves) -> Option<Option<Vec<u8>>> {
    let (chunk, local) = AT.split();
    saves
        .of(RealmId::MAIN)
        .pending_data()
        .get(&(chunk, local))
        .cloned()
}

/// A world where the keeper at `AT` has `data`.
fn kept(registry: &BlockRegistry) -> (VoxelWorld, BlockData, ChunkSaves) {
    let world = world(id(registry, "mossholm:keeper"));
    let mut data = BlockData::default();
    let mut saves = ChunkSaves::default();
    let kind = kind_at(&world, registry);
    data.set(
        AT,
        kind,
        Some(vec![7].into()),
        &mut saves.of_mut(RealmId::MAIN),
    );
    (world, data, saves)
}

#[test]
fn what_is_set_is_read_back_and_goes_in_the_batch() {
    let registry = registry();
    let (world, mut data, mut saves) = kept(&registry);
    assert_eq!(data.get(&world, &registry, AT).as_deref(), Some(&[7][..]));
    assert_eq!(data.get(&world, &registry, BESIDE), None);
    assert_eq!(written(&saves), Some(Some(vec![7])));
    assert_eq!(data.cell_bytes(AT.chunk(), AT.split().1), 1);
    assert_eq!(data.chunk_bytes(AT.chunk()), 1);
    let kind = kind_at(&world, &registry);
    data.set(AT, kind, None, &mut saves.of_mut(RealmId::MAIN));
    assert_eq!(data.get(&world, &registry, AT), None);
    assert_eq!(written(&saves), Some(None));
}

#[test]
fn only_a_block_that_says_so_keeps_data() {
    let registry = registry();
    let plain = id(&registry, "mossholm:plain");
    assert!(keeping().kind_of(&registry, plain).is_err());
    assert!(keeping().kind_of(&registry, BlockId::AIR).is_err());
}

#[test]
fn a_change_of_type_takes_the_data_away() {
    let registry = registry();
    for other in ["mossholm:plain", "mossholm:other", "mossholm:air"] {
        let (world, mut data, mut saves) = kept(&registry);
        data.follow(
            &[record(AT, id(&registry, other))],
            &registry,
            &mut saves.of_mut(RealmId::MAIN),
        );
        assert_eq!(written(&saves), Some(None), "{other}");
        // The cell holds the keeper again: what was there is gone all the same.
        assert_eq!(data.get(&world, &registry, AT), None, "{other}");
    }
}

#[test]
fn a_change_of_the_cell_beside_and_one_of_the_same_type_keep_it() {
    let registry = registry();
    let (world, mut data, mut saves) = kept(&registry);
    let keeper = id(&registry, "mossholm:keeper");
    data.follow(
        &[record(AT, keeper), record(BESIDE, BlockId::AIR)],
        &registry,
        &mut saves.of_mut(RealmId::MAIN),
    );
    assert!(data.get(&world, &registry, AT).is_some());
    assert_eq!(written(&saves), Some(Some(vec![7])));
}

/// Before the change is followed, a cell that holds another block shows nothing of the old one's.
#[test]
fn a_cell_that_holds_another_block_shows_nothing() {
    let registry = registry();
    let (mut world, data, _) = kept(&registry);
    world.set_block(AT, id(&registry, "mossholm:plain"));
    assert_eq!(data.get(&world, &registry, AT), None);
}

#[test]
fn a_chunk_brings_its_blocks_data_and_drops_that_of_a_block_that_changed() {
    let registry = registry();
    let mut data = BlockData::default();
    let mut saves = ChunkSaves::default();
    // A block that no longer says it keeps data keeps what it had.
    for name in ["mossholm:keeper", "mossholm:plain"] {
        let block = id(&registry, name);
        let world = world(block);
        data.arrived(
            AT.chunk(),
            stored(block, &[9]),
            &world,
            &registry,
            &mut saves.of_mut(RealmId::MAIN),
        );
        assert_eq!(data.get(&world, &registry, AT).as_deref(), Some(&[9][..]));
        assert_eq!(data.chunk_bytes(AT.chunk()), 1);
        assert_eq!(written(&saves), None, "nothing to write for what was read");
        data.unloaded(AT.chunk());
        assert_eq!(data.get(&world, &registry, AT), None);
    }
    // Time made it another block, or nothing, while the chunk was away.
    let keeper = id(&registry, "mossholm:keeper");
    for name in ["mossholm:other", "mossholm:air"] {
        let mut saves = ChunkSaves::default();
        let world = world(id(&registry, name));
        data.arrived(
            AT.chunk(),
            stored(keeper, &[9]),
            &world,
            &registry,
            &mut saves.of_mut(RealmId::MAIN),
        );
        assert_eq!(data.get(&world, &registry, AT), None, "{name}");
        assert_eq!(written(&saves), Some(None), "{name}: its row is deleted");
    }
}
