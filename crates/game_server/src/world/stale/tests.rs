//! A changed chunk's bytes: made when somebody reads them, once for every reader, whatever the
//! number of changes before; within the tick's room for who can wait.

use game_protocol::ChunkPayload;
use game_voxel::{BlockId, ChunkRevision, ChunkStorage, LocalPos};

use super::*;
use crate::world::chunk_data;

const POS: ChunkPos = ChunkPos::new(1, -2, 3);

/// A world of the chunks `at`, each cached at revision 0, none of them changed.
fn loaded(at: impl IntoIterator<Item = ChunkPos>) -> (VoxelWorld, ChunkMessages) {
    let mut world = VoxelWorld::default();
    let mut messages = ChunkMessages::default();
    for pos in at {
        let chunk = ChunkStorage::Uniform(BlockId(1));
        messages.0.insert(pos, chunk_data(pos, &chunk).unwrap());
        world.insert_chunk(pos, chunk);
    }
    (world, messages)
}

/// A frame that changes the block at `(x, 0, 0)` of chunk `pos`, as the edit systems do.
fn change(
    world: &mut VoxelWorld,
    messages: &mut ChunkMessages,
    stale: &mut StaleChunks,
    pos: ChunkPos,
    x: u16,
) {
    world.set_block(pos.block(LocalPos::new(x, 0, 0).unwrap()), BlockId(2));
    messages.bump_revision(pos).unwrap();
    stale.mark(pos);
}

fn payload(message: Option<&WorldToClient>) -> (ChunkRevision, ChunkPayload) {
    match message {
        Some(WorldToClient::ChunkData {
            revision, payload, ..
        }) => (*revision, payload.clone()),
        other => panic!("no chunk data: {other:?}"),
    }
}

/// Failed before: a chunk was compressed at every tick that changed it.
#[test]
fn a_chunk_changed_many_times_is_encoded_once_when_it_is_read() {
    let (mut world, mut messages) = loaded([POS]);
    let mut stale = StaleChunks::default();
    let (_, old) = payload(messages.0.get(&POS));
    for x in 0..5 {
        change(&mut world, &mut messages, &mut stale, POS, x);
    }
    assert_eq!(
        payload(messages.0.get(&POS)),
        (ChunkRevision(5), old),
        "nobody read it: nothing encoded"
    );

    let mut room = Encodings::default();
    let mut bytes = CurrentBytes::new(&mut messages, &mut stale, &world, &mut room);
    let (revision, first) = payload(bytes.current(POS));
    assert_eq!(revision, ChunkRevision(5));
    let ChunkPayload::Encoded(encoded) = &first else {
        panic!("two blocks: not uniform");
    };
    assert_eq!(
        Some(&ChunkStorage::decode_compressed(encoded.as_bytes()).unwrap()),
        world.chunk(POS)
    );
    // The next readers, in this tick or a later one, share the same bytes.
    assert_eq!(payload(bytes.current(POS)).1, first);
    assert_eq!(bytes.room.0, MAX_ENCODES_PER_TICK - 1, "encoded once");
    assert!(!stale.contains(POS));
}

/// Failed before: the palette kept the block broken since, and air went out as an encoded chunk.
#[test]
fn a_block_placed_then_broken_leaves_a_chunk_of_air_uniform() {
    let (mut world, mut messages) = (VoxelWorld::default(), ChunkMessages::default());
    let air = ChunkStorage::default();
    messages.0.insert(POS, chunk_data(POS, &air).unwrap());
    world.insert_chunk(POS, air);
    let mut stale = StaleChunks::default();
    let cell = POS.block(LocalPos::new(4, 5, 6).unwrap());
    for block in [BlockId(1), BlockId::AIR] {
        world.set_block(cell, block);
        messages.bump_revision(POS).unwrap();
        stale.mark(POS);
    }
    let mut room = Encodings::default();
    let mut bytes = CurrentBytes::new(&mut messages, &mut stale, &world, &mut room);
    assert_eq!(
        payload(bytes.current(POS)),
        (ChunkRevision(2), ChunkPayload::Uniform(BlockId::AIR))
    );
}

/// Past the tick's encodings, who can wait waits; a chunk whose bytes are current never does,
/// and a checkpoint that is due does not either.
#[test]
fn only_a_changed_chunk_waits_for_room() {
    let at = |x: usize| ChunkPos::new(i32::try_from(x).unwrap(), 0, 0);
    let last = MAX_ENCODES_PER_TICK;
    let (mut world, mut messages) = loaded((0..=last + 1).map(at));
    let mut stale = StaleChunks::default();
    for x in 0..=last {
        change(&mut world, &mut messages, &mut stale, at(x), 0);
    }
    let mut room = Encodings::default();
    let mut bytes = CurrentBytes::new(&mut messages, &mut stale, &world, &mut room);
    for x in 0..last {
        assert!(bytes.has_room(at(x)));
        assert!(bytes.current(at(x)).is_some());
    }
    assert!(!bytes.has_room(at(last)), "the tick's encodings are spent");
    assert!(bytes.has_room(at(0)) && bytes.has_room(at(last + 1)));
    let (revision, _) = payload(bytes.current(at(last)));
    assert_eq!(revision, ChunkRevision(1), "due: encoded all the same");
    assert!(
        CurrentBytes::new(&mut messages, &mut stale, &world, &mut Encodings::default())
            .has_room(at(last))
    );
}

/// A chunk that left the memory leaves nothing behind it here.
#[test]
fn an_unloaded_chunk_is_forgotten() {
    let (mut world, mut messages) = loaded([POS]);
    let mut stale = StaleChunks::default();
    change(&mut world, &mut messages, &mut stale, POS, 0);
    world.remove_chunk(POS);
    messages.0.remove(&POS);
    stale.unloaded(POS);
    let mut room = Encodings::default();
    let mut bytes = CurrentBytes::new(&mut messages, &mut stale, &world, &mut room);
    assert!(!bytes.is_loaded(POS));
    assert!(bytes.current(POS).is_none());
    assert!(!stale.failed, "gone is not a failure");
}
