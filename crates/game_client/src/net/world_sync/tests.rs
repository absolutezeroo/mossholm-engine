//! What the client accepts of a message: chunks, their layers, revisions, acks.

use game_protocol::{ChunkPayload, EditResult, EncodedChunk};
use game_voxel::{
    BlockFlags, BlockId, BlockPos, BlockRegistry, ChunkStorage, LocalPos, chunk::FluidLayerError,
};

use super::arrivals::{is_blocks_cell, trusted_ack};
use super::decode::decode_chunk;
use super::*;

fn registry() -> BlockRegistry {
    crate::content::load_shipped_registry().expect("shipped content loads")
}

const ORIGIN: ChunkPos = ChunkPos::new(0, 0, 0);

#[test]
fn a_refusal_with_an_unknown_block_is_not_trusted() {
    let pos = BlockPos::new(1, 2, 3);
    let known = EditResult::Rejected {
        pos,
        actual: BlockId(4),
        actual_second: BlockId(3),
        actual_fluid: BlockId(2),
    };
    assert_eq!(trusted_ack(known, 5), Ok(known));
    assert_eq!(
        trusted_ack(EditResult::Accepted, 0),
        Ok(EditResult::Accepted)
    );
    let unknown = EditResult::Rejected {
        pos,
        actual: BlockId(5),
        actual_second: BlockId::AIR,
        actual_fluid: BlockId::AIR,
    };
    assert_eq!(trusted_ack(unknown, 5), Err(BlockId(5)));
    // The second part is checked too.
    let unknown_second = EditResult::Rejected {
        pos,
        actual: BlockId(4),
        actual_second: BlockId(9),
        actual_fluid: BlockId::AIR,
    };
    assert_eq!(trusted_ack(unknown_second, 5), Err(BlockId(9)));
    // And the fluid.
    let unknown_fluid = EditResult::Rejected {
        pos,
        actual: BlockId(4),
        actual_second: BlockId::AIR,
        actual_fluid: BlockId(7),
    };
    assert_eq!(trusted_ack(unknown_fluid, 5), Err(BlockId(7)));
}

/// ADR 0047: a fluid layer is decoded and checked with the chunk: its ids known,
/// fluids only, each in a cell that holds one, and no fluid among the blocks.
#[test]
fn a_fluid_layer_is_checked_with_its_chunk() {
    let registry = registry();
    let id = |name: &str| registry.id_of(name).unwrap();
    let stone = ChunkPayload::Uniform(id("mossholm_survival:stone"));
    let fluid = (0..registry.len())
        .filter_map(|raw| u16::try_from(raw).ok().map(BlockId))
        .find(|&id| registry.is(id, BlockFlags::LIQUID))
        .unwrap();
    let sea = ChunkPayload::Uniform(fluid);
    let air = ChunkPayload::Uniform(BlockId::AIR);
    let decode = |blocks, fluids| decode_cells(ORIGIN, blocks, [None, Some(fluids)], &registry);
    let received = decode(&air, &sea).unwrap();
    assert_eq!(received.fluids, Some(ChunkStorage::Uniform(fluid)));
    let refused = |blocks, fluids| decode(blocks, fluids).map(|_| ()).unwrap_err();
    assert_eq!(
        refused(&stone, &sea),
        ChunkError::Fluids(FluidLayerError::NotHeld)
    );
    assert_eq!(
        refused(&air, &stone),
        ChunkError::Fluids(FluidLayerError::NotAFluid)
    );
    assert_eq!(
        refused(&sea, &air),
        ChunkError::Fluids(FluidLayerError::FluidInBlockLayer)
    );
    let unknown = BlockId(u16::try_from(registry.len()).unwrap());
    assert_eq!(
        refused(&air, &ChunkPayload::Uniform(unknown)),
        ChunkError::UnknownBlock(unknown)
    );
}

/// ADR 0109: what waited to be taken out of a land goes with it; the messages are of the next one.
#[test]
fn a_land_left_keeps_its_messages_and_not_its_unloads() {
    let mut inbox = WorldInbox::default();
    let link = World::new().spawn_empty().id();
    let message = WorldToClient::ChunkUnload { pos: ORIGIN };
    inbox.queue.push(link, 0, message);
    inbox.unloads.insert(ORIGIN);
    inbox.leave_land();
    assert_eq!((inbox.waiting(), inbox.pending_unloads()), (1, 0));
}

#[test]
fn chunk_acks_cover_the_count_once() {
    assert_eq!(chunk_acks(0).count(), 0);
    assert_eq!(chunk_acks(7).collect::<Vec<_>>(), [7]);
    let big: Vec<_> = chunk_acks(usize::from(u16::MAX) * 2 + 3).collect();
    assert_eq!(big, [u16::MAX, u16::MAX, 3]);
}

#[test]
fn revisions_must_follow_each_other() {
    let check = |held, received| RevisionCheck::of(ChunkRevision(held), ChunkRevision(received));
    assert_eq!(check(0, 1), RevisionCheck::Next);
    assert_eq!(check(u32::MAX, 0), RevisionCheck::Next, "wraps");
    assert_eq!(check(5, 5), RevisionCheck::Old);
    assert_eq!(check(5, 4), RevisionCheck::Old);
    assert_eq!(
        check(1, u32::MAX),
        RevisionCheck::Old,
        "older across the wrap"
    );
    assert_eq!(check(5, 7), RevisionCheck::Gap);
    assert_eq!(check(u32::MAX, 3), RevisionCheck::Gap);
}

#[test]
fn uniform_and_encoded_chunks_decode() {
    let registry = registry();
    let stone = registry.id_of("mossholm_survival:stone").unwrap();
    let uniform = decode_chunk(ORIGIN, &ChunkPayload::Uniform(stone), &registry);
    assert_eq!(uniform, Ok(ChunkStorage::Uniform(stone)));

    let mut chunk = ChunkStorage::default();
    chunk.set(LocalPos::new(1, 2, 3).unwrap(), stone);
    let bytes = EncodedChunk::try_from(chunk.encode_compressed().unwrap()).unwrap();
    let decoded = decode_chunk(ORIGIN, &ChunkPayload::Encoded(bytes), &registry);
    assert_eq!(decoded, Ok(chunk));
}

/// A chunk with a second layer decodes when each of its pairs is a cell in its
/// one form; a layer of air only is no layer; a pair making no cell refuses the chunk,
/// and an unknown id in the layer is an unknown block.
#[test]
fn a_second_layer_is_checked_pair_by_pair() {
    let slab = "(color: (1, 1, 1), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, \
                    8, 16)]))])";
    let files: Vec<(&str, &str)> = game_content::test_support::GAME_BLOCK_FILES
        .iter()
        .copied()
        .chain([("test_oak_slab.ron", slab)])
        .collect();
    let registry = game_content::test_support::shipped_with(&files)
        .unwrap()
        .registry;
    let id = |key: &str| {
        registry
            .resolve_name(key)
            .and_then(|full| registry.id_of(&full))
            .unwrap()
    };
    let (stone, oak) = (
        id("mossholm_survival:cobblestone_slab[half_cell=bottom]"),
        id("mossholm_survival:test_oak_slab[half_cell=top]"),
    );
    let local = LocalPos::new(1, 2, 3).unwrap();
    let encoded = |chunk: &ChunkStorage| {
        ChunkPayload::Encoded(EncodedChunk::try_from(chunk.encode_compressed().unwrap()).unwrap())
    };
    let mut blocks = ChunkStorage::default();
    blocks.set(local, stone);
    let mut parts = ChunkStorage::default();
    parts.set(local, oak);
    let received = decode_cells(
        ORIGIN,
        &encoded(&blocks),
        [Some(&encoded(&parts)), None],
        &registry,
    )
    .unwrap();
    assert_eq!(received.parts.as_ref().map(|p| p.get(local)), Some(oak));
    let air = ChunkPayload::Uniform(BlockId::AIR);
    let received = decode_cells(
        ORIGIN,
        &encoded(&blocks),
        [Some(&air), Some(&air)],
        &registry,
    )
    .unwrap();
    assert!(received.parts.is_none(), "a layer of air is no layer");
    assert!(received.fluids.is_none(), "nor is a fluid one");
    // The oak half over air, and the stone half under a stone half: no cell.
    for (first, second) in [(BlockId::AIR, oak), (stone, stone)] {
        let mut blocks = ChunkStorage::default();
        blocks.set(local, first);
        let mut parts = ChunkStorage::default();
        parts.set(local, second);
        assert_eq!(
            decode_cells(
                ORIGIN,
                &encoded(&blocks),
                [Some(&encoded(&parts)), None],
                &registry,
            )
            .map(|_| ()),
            Err(ChunkError::InvalidCell)
        );
    }
    let unknown = BlockId(u16::try_from(registry.len()).unwrap());
    assert_eq!(
        decode_cells(
            ORIGIN,
            &encoded(&blocks),
            [Some(&ChunkPayload::Uniform(unknown)), None],
            &registry
        )
        .map(|_| ()),
        Err(ChunkError::UnknownBlock(unknown))
    );
}

#[test]
fn invalid_chunks_are_refused() {
    let registry = registry();
    let air = ChunkPayload::Uniform(BlockId::AIR);
    let below = ChunkPos::new(0, -10_000, 0);
    assert_eq!(
        decode_chunk(below, &air, &registry),
        Err(ChunkError::OutOfWorld)
    );

    let garbage = ChunkPayload::Encoded(EncodedChunk::try_from(vec![0xFF; 7]).unwrap());
    assert!(matches!(
        decode_chunk(ORIGIN, &garbage, &registry),
        Err(ChunkError::Decode(_))
    ));

    let unknown = BlockId(u16::try_from(registry.len()).unwrap());
    assert_eq!(
        decode_chunk(ORIGIN, &ChunkPayload::Uniform(unknown), &registry),
        Err(ChunkError::UnknownBlock(unknown))
    );
    let mut chunk = ChunkStorage::default();
    chunk.set(LocalPos::new(31, 31, 31).unwrap(), unknown);
    let bytes = EncodedChunk::try_from(chunk.encode_compressed().unwrap()).unwrap();
    assert_eq!(
        decode_chunk(ORIGIN, &ChunkPayload::Encoded(bytes), &registry),
        Err(ChunkError::UnknownBlock(unknown))
    );
}

/// A direct chunk has no palette to check: its voxels are read, and one unknown id is
/// enough to refuse it.
#[test]
fn direct_chunks_are_checked_voxel_by_voxel() {
    let registry = registry();
    let unknown = BlockId(u16::try_from(registry.len()).unwrap());
    let voxels = vec![BlockId::AIR; game_voxel::CHUNK_VOLUME].into_boxed_slice();
    let mut chunk = ChunkStorage::Direct(voxels.try_into().unwrap());
    assert!(chunk.palette().is_none());
    let encoded = |chunk: &ChunkStorage| {
        ChunkPayload::Encoded(EncodedChunk::try_from(chunk.encode_compressed().unwrap()).unwrap())
    };
    assert!(decode_chunk(ORIGIN, &encoded(&chunk), &registry).is_ok());
    chunk.set(LocalPos::new(31, 31, 31).unwrap(), unknown);
    assert_eq!(
        decode_chunk(ORIGIN, &encoded(&chunk), &registry),
        Err(ChunkError::UnknownBlock(unknown))
    );
}

/// A fluid named as a block, by a change or by an edit's refusal, never enters the block
/// layers.
#[test]
fn a_fluid_is_no_blocks_cell() {
    let registry = game_content::test_support::shipped_registry();
    let id = |name: &str| {
        let key = registry.resolve_name(name).unwrap();
        registry.id_of(&key).unwrap()
    };
    let (stone, water) = (id("mossholm_survival:stone"), id("mossholm_survival:water"));
    assert!(is_blocks_cell(&registry, Cell::single(stone)));
    assert!(is_blocks_cell(&registry, Cell::single(BlockId::AIR)));
    assert!(!is_blocks_cell(&registry, Cell::single(water)));
}
