//! One batch for every realm (ADR 0109), and the same place in two of them is two chunks.

use game_persistence::Request;

use super::*;
use crate::streaming::ChunkBytes;

/// The chunks of each realm that is open.
struct Open(BTreeMap<RealmId, ChunkMessages>);

impl RealmBytes for &Open {
    fn of(&mut self, realm: RealmId) -> Option<impl ChunkBytes + '_> {
        self.0.get(&realm)
    }
}

fn other() -> RealmId {
    RealmId::new(3).unwrap()
}

/// The chunk at the same place is loaded in the main realm, of the block 1, and in the other, of the block 2.
fn both(pos: ChunkPos) -> Open {
    Open(BTreeMap::from([
        (RealmId::MAIN, messages_with(pos, 1, 1)),
        (other(), messages_with(pos, 1, 2)),
    ]))
}

/// An edit of one realm is journaled there, with the checkpoint of its own chunk: the other's is neither saved nor
/// held until the writer answers.
#[test]
fn an_edit_is_saved_in_its_realm_alone() {
    let pos = chunk_x(0);
    let cell = pos.block(LocalPos::default());
    let mut saves = ChunkSaves::default();
    saves
        .of_mut(other())
        .record([record(cell, 1)], DEFAULT_CHECKPOINT_EDITS, Tick(0));
    assert!(saves.of(other()).is_unconfirmed(pos));
    assert!(!saves.of(RealmId::MAIN).is_unconfirmed(pos));

    let mut sent = None;
    saves.send_with(&both(pos), DUE_ONLY, |request| {
        let Request::CommitTick(batch) = request else {
            panic!("a tick is committed");
        };
        sent = Some(batch);
        Ok(RequestId(1))
    });
    let batch = sent.unwrap();
    let key = ChunkKey::of(other(), pos).unwrap();
    assert_eq!(batch.edits.len(), 1);
    assert_eq!(batch.edits[0].chunk, key);
    let saved: Vec<_> = (batch.checkpoints.iter())
        .map(|checkpoint| (checkpoint.chunk, checkpoint.blob.decode().unwrap()))
        .collect();
    assert_eq!(saved, [(key, ChunkStorage::Uniform(BlockId(2)))]);
    assert!(saves.of(other()).is_on_disk(pos));
    assert!(!saves.of(RealmId::MAIN).is_on_disk(pos));

    assert!(saves.on_reply(&committed(1, &[])));
    assert!(!saves.of(other()).is_unconfirmed(pos));
}

/// Both in the batch of one tick: one transaction, whatever realms it touched.
#[test]
fn a_tick_that_changes_two_realms_is_one_batch() {
    let pos = chunk_x(0);
    let cell = pos.block(LocalPos::default());
    let mut saves = ChunkSaves::default();
    for realm in [other(), RealmId::MAIN] {
        let edit = record(cell, 1);
        (saves.of_mut(realm)).record([edit], DEFAULT_CHECKPOINT_EDITS, Tick(0));
    }
    let batch = saves.take_batch(&both(pos), DUE_ONLY).unwrap();
    let keys = [RealmId::MAIN, other()].map(|realm| ChunkKey::of(realm, pos).unwrap());
    let saved: Vec<ChunkKey> = batch.checkpoints.iter().map(|saved| saved.chunk).collect();
    assert_eq!(saved, keys, "the main realm first");
    let mut edited: Vec<ChunkKey> = batch.edits.iter().map(|edit| edit.chunk).collect();
    assert_eq!(edited, [keys[1], keys[0]], "in the order of the game");
    edited.sort_unstable();
    assert!(saves.take_batch(&both(pos), DUE_ONLY).is_none());
}

/// What is known of a chunk goes with it, and with no other at its place.
#[test]
fn a_chunk_that_leaves_one_realm_stays_known_in_the_other() {
    let pos = chunk_x(0);
    let mut saves = ChunkSaves::default();
    for realm in [RealmId::MAIN, other()] {
        saves.of_mut(realm).mark_on_disk(pos, 2);
        saves.of_mut(realm).mark_explored(chunk_x(1));
    }
    saves.of_mut(other()).forget(pos);
    assert!(!saves.of(other()).is_on_disk(pos));
    assert_eq!(saves.of(other()).journal_rows(pos), 0);
    assert!(saves.of(RealmId::MAIN).is_on_disk(pos));
    assert_eq!(saves.of(RealmId::MAIN).journal_rows(pos), 2);
    // The unload of one waits for the first save of its own.
    assert!(saves.of_mut(other()).wants_unload(chunk_x(1), 8));
    assert!(saves.first_saves.is_waiting(RealmChunk {
        realm: other(),
        pos: chunk_x(1),
    }));
    assert!(!saves.first_saves.is_waiting(in_main(chunk_x(1))));
}

/// A realm that closed has no chunk loaded: its first saves are forgotten, and hold no place.
#[test]
fn the_first_save_of_a_realm_that_is_not_open_is_forgotten() {
    let mut saves = ChunkSaves::default();
    saves.of_mut(other()).mark_explored(chunk_x(0));
    let mut schedule = DUE_ONLY;
    schedule.budget = 8;
    assert!(saves.take_batch(&Open(BTreeMap::new()), schedule).is_none());
    assert!(!saves.of(other()).needs_first_save(chunk_x(0)));
    assert!(!saves.halted());
}

/// The chunks encoded for the saves that can wait are bounded for a tick, whatever realms they are of and however
/// many are read: the bound is not one for each realm, nor for each chunk.
#[test]
fn the_realms_share_the_encodings_of_a_tick() {
    use crate::realm::{MainState as _, open_realm};
    use crate::world::{MAX_ENCODES_PER_TICK, chunk_data};

    let count = i32::try_from(MAX_ENCODES_PER_TICK).unwrap();
    let mut app = App::new();
    app.init_main::<ChunkMessages>()
        .init_main::<StaleChunks>()
        .init_main::<RealmBlocks>();
    for number in [RealmId::MAIN, other()] {
        let (mut blocks, mut messages, mut stale) =
            <(RealmBlocks, ChunkMessages, StaleChunks)>::default();
        for pos in (0..count).map(chunk_x) {
            let chunk = ChunkStorage::Uniform(BlockId(1));
            messages.0.insert(pos, chunk_data(pos, &chunk).unwrap());
            blocks.insert_chunk(pos, chunk);
            stale.mark(pos);
        }
        let realm = open_realm(app.world_mut(), number);
        (app.world_mut().entity_mut(realm)).insert((blocks, messages, stale));
    }
    app.add_systems(Update, move |mut realms: Realms<'_, '_, SavedLand>| {
        let mut bytes = SavedBytes {
            realms: &mut realms,
            room: Encodings::default(),
        };
        let mut encoded = 0;
        for pos in (0..count).map(chunk_x) {
            for realm in [RealmId::MAIN, other()] {
                let mut bytes = bytes.of(realm).unwrap();
                if bytes.has_room(pos) {
                    assert!(bytes.current(pos).is_some());
                    encoded += 1;
                }
            }
        }
        assert_eq!(encoded, MAX_ENCODES_PER_TICK);
    });
    app.update();
}
