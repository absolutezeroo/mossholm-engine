//! What blocks hold of fluids: taken in with a chunk, followed through the changes of its cells.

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
            (
                "tank.ron",
                "(color: (1, 1, 1), properties: { \"level\": int(0, 3) })",
            ),
            ("other.ron", "(color: (2, 2, 2))"),
        ],
    )
    .unwrap()
}

fn id(registry: &BlockRegistry, name: &str) -> BlockId {
    let kind = registry.type_of(name).unwrap();
    registry.default_state(kind).unwrap()
}

fn held(amount: u32) -> FluidRecord {
    FluidRecord {
        fluid: "ns:flows".to_owned(),
        amount: amount.try_into().unwrap(),
    }
}

fn world(block: BlockId) -> VoxelWorld {
    let mut world = VoxelWorld::default();
    world.insert_chunk(AT.chunk(), ChunkStorage::Uniform(block));
    world
}

/// What a chunk saved with the block `saved_as` everywhere reads back for `AT`.
fn stored(saved_as: BlockId) -> LoadedFluids {
    let stored = StoredFluids {
        cells: vec![(AT.split().1, held(5))],
        unreadable: 0,
    };
    LoadedFluids::read(stored, &ChunkStorage::Uniform(saved_as))
}

/// What `saves`' next batch says of `AT`: `None` for nothing.
fn written(saves: &ChunkSaves) -> Option<Option<FluidRecord>> {
    saves
        .of(RealmId::MAIN)
        .pending_fluids()
        .get(&AT.split())
        .cloned()
}

fn record(block: BlockId) -> EditRecord {
    EditRecord {
        pos: AT,
        block,
        second: BlockId::AIR,
        fluid: BlockId::AIR,
        revision: ChunkRevision(1),
    }
}

#[test]
fn a_chunk_brings_what_its_blocks_hold_and_drops_that_of_one_that_changed() {
    let registry = registry();
    let (tank, other) = (
        id(&registry, "mossholm:tank"),
        id(&registry, "mossholm:other"),
    );
    let mut saves = ChunkSaves::default();
    let mut kept = BlockFluids::default();
    kept.arrived(
        AT.chunk(),
        stored(tank),
        &world(tank),
        &registry,
        &mut saves.of_mut(RealmId::MAIN),
    );
    assert_eq!(kept.get(AT), Some(&held(5)));
    assert_eq!(written(&saves), None, "nothing to write");
    kept.unloaded(AT.chunk());
    assert_eq!(kept.get(AT), None);
    assert_eq!(written(&saves), None, "its row stays as it is");

    kept.arrived(
        AT.chunk(),
        stored(tank),
        &world(other),
        &registry,
        &mut saves.of_mut(RealmId::MAIN),
    );
    assert_eq!(kept.get(AT), None);
    assert_eq!(written(&saves), Some(None));
}

#[test]
fn what_a_block_holds_goes_with_its_type_alone() {
    let registry = registry();
    let tank = id(&registry, "mossholm:tank");
    let kind = registry.block_type(tank).unwrap();
    let mut states = registry
        .ids()
        .filter(|&id| registry.block_type(id) == Some(kind));
    let fuller = states.find(|&id| id != tank).unwrap();
    let mut saves = ChunkSaves::default();
    let mut kept = BlockFluids::default();
    kept.set((AT, kind), "ns:flows", 7, &mut saves.of_mut(RealmId::MAIN));
    assert_eq!(kept.get(AT), Some(&held(7)));
    assert_eq!(written(&saves), Some(Some(held(7))));
    kept.follow(
        &[record(fuller)],
        &registry,
        &mut saves.of_mut(RealmId::MAIN),
    );
    assert_eq!(kept.get(AT), Some(&held(7)), "a change of state");
    // Broken, and one of the same type put there in the same tick: a new block, empty.
    kept.follow(
        &[record(BlockId::AIR), record(tank)],
        &registry,
        &mut saves.of_mut(RealmId::MAIN),
    );
    assert_eq!(kept.get(AT), None);
    assert_eq!(written(&saves), Some(None));
    kept.set((AT, kind), "ns:flows", 7, &mut saves.of_mut(RealmId::MAIN));
    kept.set((AT, kind), "ns:flows", 0, &mut saves.of_mut(RealmId::MAIN));
    assert_eq!((kept.get(AT), written(&saves)), (None, Some(None)));
}
