//! Block updates (step B1-10b): the queue, the support rule, and a frame's settling.

use game_content::test_support::{CORE_DIR, CORE_MANIFEST};
use game_sim::{Edit, Tick};
use game_voxel::{BlockId, ChunkPos, ChunkStorage, Face};

use super::*;
use crate::ChunkMessages;
use crate::edit::{EditContext, EditLimiter, EditLimits, Editor, FrameEdits, Requester};
use crate::world::{ChunkResidency, ModifiedCaps};

/// Air, stone, a flower that needs a support, a replaceable grass.
fn registry() -> BlockRegistry {
    game_content::load_core_pack(
        CORE_DIR,
        CORE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "flower.ron",
                "(solid: false, opaque: false, color: (9, 0, 0), components: [requires_support(side: below)])",
            ),
            ("stone.ron", "(color: (1, 1, 1))"),
        ],
    )
    .unwrap()
}

const CAPS: ModifiedCaps = ModifiedCaps {
    global: 100,
    per_client: 100,
};

fn id(registry: &BlockRegistry, name: &str) -> BlockId {
    registry.id_of(name).unwrap()
}

#[test]
fn the_queue_keeps_each_cell_once_in_order() {
    let mut updates = BlockUpdates::default();
    let a = BlockPos::new(0, 0, 0);
    let b = BlockPos::new(5, 1, 0);
    updates.changed(a);
    updates.changed(b);
    updates.changed(a);
    assert_eq!(updates.len(), 2);
    assert_eq!(updates.next(), Some(Face::PosY.neighbor(a)));
    // Out of the queue, a cell may come back.
    updates.changed(a);
    assert_eq!(updates.next(), Some(Face::PosY.neighbor(b)));
    assert_eq!(updates.next(), Some(Face::PosY.neighbor(a)));
    assert_eq!(updates.next(), None);
}

#[test]
fn a_full_queue_drops_and_counts() {
    let mut updates = BlockUpdates::default();
    for x in 0..=i32::try_from(MAX_QUEUED_BLOCK_UPDATES).unwrap() {
        updates.changed(BlockPos::new(x, 0, 0));
    }
    assert_eq!(updates.len(), MAX_QUEUED_BLOCK_UPDATES);
    assert_eq!(updates.dropped, 1);
}

#[test]
fn only_a_block_needing_support_over_a_known_non_solid_cell_is_unsupported() {
    let registry = registry();
    let (stone, flower) = (
        id(&registry, "mossholm:stone"),
        id(&registry, "mossholm:flower"),
    );
    let mut world = VoxelWorld::default();
    world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    let at = |x| BlockPos::new(x, 1, 0);
    world.set_block(at(0), flower);
    world.set_block(BlockPos::new(1, 0, 0), stone);
    world.set_block(at(1), flower);
    world.set_block(at(2), stone);
    assert!(unsupported(&world, &registry, at(0)), "over air");
    assert!(!unsupported(&world, &registry, at(1)), "on stone");
    assert!(
        !unsupported(&world, &registry, at(2)),
        "stone needs no support"
    );
    assert!(!unsupported(&world, &registry, at(3)), "air");
    // Over a chunk not loaded: unknown, never broken.
    world.set_block(BlockPos::new(4, 0, 0), flower);
    assert!(!unsupported(&world, &registry, BlockPos::new(4, 0, 0)));
}

/// End to end in one frame: digging out the stone under a column of two flowers breaks both
/// (each break queues the cell above it), each as a journaled change of the frame; a budget
/// of one leaves the second for the next tick.
#[test]
fn digging_out_a_support_breaks_the_blocks_it_held() {
    let registry = registry();
    let (stone, flower) = (
        id(&registry, "mossholm:stone"),
        id(&registry, "mossholm:flower"),
    );
    let fresh = || {
        let mut world = VoxelWorld::default();
        world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
        world.set_block(BlockPos::new(2, 0, 0), stone);
        world.set_block(BlockPos::new(2, 1, 0), stone);
        // A flower on the stone column, a second flower on the first (not solid: a world
        // may hold one from before the rule; it falls with the first).
        world.set_block(BlockPos::new(2, 2, 0), flower);
        world.set_block(BlockPos::new(2, 3, 0), flower);
        world
    };
    for (budget, broken_first_tick) in [(16, 2), (1, 1)] {
        let mut world = fresh();
        let mut messages = ChunkMessages::default();
        let chunk = ChunkPos::new(0, 0, 0);
        messages.0.insert(
            chunk,
            crate::chunk_data(chunk, world.chunk(chunk).unwrap()).unwrap(),
        );
        let mut residency = ChunkResidency::default();
        let mut updates = BlockUpdates::default();
        let mut limiter = EditLimiter::new(Tick(0), &EditLimits::default());
        let mut frame = FrameEdits::new(false);
        let mut ctx = EditContext {
            world: &mut world,
            registry: &registry,
            players: &[],
            residency: &mut residency,
            caps: ModifiedCaps {
                global: 100,
                per_client: 100,
            },
            now: Tick(100),
        };
        let editor = Editor {
            feet: game_voxel::SubBlockPos::from_block(BlockPos::new(2, 1, 2)),
            player: game_protocol::PlayerId::new(1).unwrap(),
        };
        frame.request(
            &mut ctx,
            &mut messages,
            Requester {
                link: Entity::PLACEHOLDER,
                editor: Some(editor),
                limiter: &mut limiter,
            },
            1,
            Edit::Break {
                block: BlockPos::new(2, 1, 0),
            },
        );
        frame.settle(
            &mut world,
            &registry,
            &mut residency,
            CAPS,
            &mut messages,
            &mut updates,
            budget,
        );
        let changed: Vec<BlockPos> = frame.records().map(|record| record.pos).collect();
        let mut expected = vec![BlockPos::new(2, 1, 0), BlockPos::new(2, 2, 0)];
        if broken_first_tick == 2 {
            expected.push(BlockPos::new(2, 3, 0));
        }
        assert_eq!(changed, expected, "budget {budget}");
        assert_eq!(updates.broken, broken_first_tick);
        assert_eq!(world.block(BlockPos::new(2, 2, 0)), Some(BlockId::AIR));
        // The chunk is marked modified: it waits for its save.
        assert!(residency.is_modified(chunk));
        // The cached chunk holds the final blocks (re-encoded once, after the breaks).
        let Some(game_protocol::WorldToClient::ChunkData { payload, .. }) = messages.0.get(&chunk)
        else {
            panic!("the chunk's cached message");
        };
        assert_eq!(
            Some(payload),
            crate::world::chunk_payload(world.chunk(chunk).unwrap())
                .ok()
                .as_ref()
        );
        // Revisions follow the changes, one each.
        let revisions: Vec<u32> = frame.records().map(|record| record.revision.0).collect();
        assert_eq!(
            revisions,
            (1..=u32::try_from(expected.len()).unwrap()).collect::<Vec<_>>()
        );
        if budget == 1 {
            // The second flower waits for the next tick's frame.
            let mut next = FrameEdits::new(false);
            next.settle(
                &mut world,
                &registry,
                &mut residency,
                CAPS,
                &mut messages,
                &mut updates,
                budget,
            );
            assert_eq!(world.block(BlockPos::new(2, 3, 0)), Some(BlockId::AIR));
            assert_eq!(updates.broken, 2);
        }
    }
}

/// While the world cannot be saved, nothing breaks: the cells wait in the queue.
#[test]
fn nothing_breaks_while_the_saves_are_off() {
    let registry = registry();
    let flower = id(&registry, "mossholm:flower");
    let mut world = VoxelWorld::default();
    world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    world.set_block(BlockPos::new(0, 1, 0), flower);
    let mut updates = BlockUpdates::default();
    updates.changed(BlockPos::new(0, 0, 0));
    let mut frame = FrameEdits::new(true);
    frame.settle(
        &mut world,
        &registry,
        &mut ChunkResidency::default(),
        CAPS,
        &mut ChunkMessages::default(),
        &mut updates,
        16,
    );
    assert_eq!(world.block(BlockPos::new(0, 1, 0)), Some(flower));
    assert_eq!(updates.len(), 1);
}

/// The modified chunks' bound holds for breaks: one that would modify a new chunk past it is
/// not made (counted); in a chunk already modified it is.
#[test]
fn a_break_never_modifies_a_new_chunk_past_the_cap() {
    let registry = registry();
    let flower = id(&registry, "mossholm:flower");
    for (already_modified, broken) in [(false, 0), (true, 1)] {
        let mut world = VoxelWorld::default();
        let chunk = ChunkPos::new(0, 0, 0);
        world.insert_chunk(chunk, ChunkStorage::default());
        world.set_block(BlockPos::new(0, 1, 0), flower);
        let mut messages = ChunkMessages::default();
        messages.0.insert(
            chunk,
            crate::chunk_data(chunk, world.chunk(chunk).unwrap()).unwrap(),
        );
        let mut residency = ChunkResidency::default();
        // The cap is full with another chunk.
        residency.mark_modified_by(ChunkPos::new(9, 0, 0), None);
        if already_modified {
            residency.mark_modified_by(chunk, None);
        }
        let mut updates = BlockUpdates::default();
        updates.changed(BlockPos::new(0, 0, 0));
        let mut frame = FrameEdits::new(false);
        frame.settle(
            &mut world,
            &registry,
            &mut residency,
            ModifiedCaps {
                global: 1,
                per_client: 100,
            },
            &mut messages,
            &mut updates,
            16,
        );
        assert_eq!(updates.broken, broken);
        assert_eq!(updates.capped, 1 - broken);
        assert_eq!(frame.records().count(), usize::try_from(broken).unwrap());
    }
}
