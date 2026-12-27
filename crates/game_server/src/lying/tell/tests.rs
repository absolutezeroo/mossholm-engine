//! What a client is told: that it always knows exactly the stacks of the chunks it was told of, whatever way
//! they and its player go.

use std::collections::BTreeMap;

use game_protocol::LyingId;

use super::super::tests::lies;
use super::super::{Crossing, Lies};
use super::*;

const A: ChunkPos = ChunkPos::new(0, 0, 0);
const B: ChunkPos = ChunkPos::new(1, 0, 0);

/// A client as `game_client` keeps what it is told: an id told twice, or of one it does not know, is told
/// wrongly.
#[derive(Default)]
struct Client {
    known: KnownLying,
    stacks: BTreeMap<LyingId, u16>,
}

impl Client {
    fn hears(&mut self, lying: &Lying, centre: ChunkPos, holds: &[ChunkPos]) -> Vec<LyingEvent> {
        let touched = (lying.happened.iter())
            .map(|happened| match *happened {
                Happened::In(chunk, _) | Happened::Crossed { to: chunk, .. } => chunk,
            })
            .collect();
        let near = (Some(centre), 4);
        let holds = |chunk: ChunkPos| holds.contains(&chunk);
        let events = self.known.follow((lying, &touched), near, holds, true);
        for event in &events {
            match *event {
                LyingEvent::Here(stack) | LyingEvent::Came(stack) => {
                    self.stacks.insert(stack.id, stack.count.get());
                }
                LyingEvent::Taken { id, left: 0, .. } | LyingEvent::Gone { id, .. } => {
                    assert!(self.stacks.remove(&id).is_some(), "{event:?}");
                }
                LyingEvent::Taken {
                    id, left: count, ..
                } => {
                    assert!(self.stacks.insert(id, count).is_some(), "{event:?}");
                }
                LyingEvent::Count { id, count } => {
                    assert!(self.stacks.insert(id, count.get()).is_some(), "{event:?}");
                }
                LyingEvent::Moves { id, .. } | LyingEvent::Rests { id, .. } => {
                    assert!(self.stacks.contains_key(&id), "{event:?}");
                }
            }
        }
        events
    }
}

fn heard(lying: &mut Lying) {
    lying.happened.clear();
    lying.came.clear();
}

fn to_b(lying: &Lying, id: LyingId) -> Crossing {
    let Lies { mut body, .. } = *lying.get(id).unwrap();
    body.at.x = 33 * game_voxel::SUB_BLOCK_UNITS;
    Crossing { id, to: B, body }
}

#[test]
fn a_chunk_is_told_whole_once_it_is_held() {
    let mut lying = Lying::default();
    let id = lying.put(lies(5, 0, 0), false).unwrap();
    heard(&mut lying);
    let mut client = Client::default();
    assert_eq!(client.hears(&lying, A, &[]), []);
    // Held later: found within a few ticks, once.
    let told: Vec<_> = (0..20)
        .flat_map(|_| client.hears(&lying, A, &[A]))
        .collect();
    assert!(matches!(told.as_slice(), [LyingEvent::Here(stack)] if stack.id == id));
    // One thrown there now is said to come; one of a chunk not told yet too.
    lying.put(lies(6, 0, 1), true).unwrap();
    let told = client.hears(&lying, A, &[A]);
    assert!(matches!(told.as_slice(), [LyingEvent::Came(_)]));
    let told = Client::default().hears(&lying, A, &[A]);
    assert!(matches!(
        told.as_slice(),
        [LyingEvent::Here(_), LyingEvent::Came(_)]
    ));
    heard(&mut lying);
    // The player goes away: all of them go.
    client.hears(&lying, ChunkPos::new(9, 0, 0), &[A]);
    assert!(client.stacks.is_empty() && client.known.chunks.is_empty());
}

#[test]
fn one_that_changes_chunk_is_followed() {
    for (holds, before, after) in [
        (&[A, B][..], 1, 1),
        (&[A][..], 1, 0),
        (&[B][..], 0, 1),
        (&[][..], 0, 0),
    ] {
        let mut lying = Lying::default();
        let id = lying.put(lies(31, 0, 0), true).unwrap();
        // Another in the other chunk, so that it is told of from the start.
        lying.put(lies(40, 0, 0), false).unwrap();
        let mut client = Client::default();
        client.hears(&lying, A, holds);
        heard(&mut lying);
        let has = |client: &Client| usize::from(client.stacks.contains_key(&id));
        assert_eq!(has(&client), before, "{holds:?}");
        let crossing = to_b(&lying, id);
        lying.cross(crossing, 1);
        client.hears(&lying, A, holds);
        assert_eq!(has(&client), after, "{holds:?}");
    }
}

/// In the tick in which it is taken, or crosses, the client also loses the chunk or learns of it.
#[test]
fn all_at_once_leaves_nothing_behind() {
    let start = || {
        let mut lying = Lying::default();
        let ids = [0, 1].map(|slot| lying.put(lies(5, 0, slot), false).unwrap());
        let mut client = Client::default();
        client.hears(&lying, A, &[A, B]);
        assert_eq!(client.stacks.len(), 2);
        heard(&mut lying);
        (lying, client, ids)
    };
    let (mut lying, mut client, [one, two]) = start();
    lying.take(one, lying.get(one).unwrap().body.at, 0);
    let crossing = to_b(&lying, two);
    lying.cross(crossing, 0);
    client.hears(&lying, A, &[B]);
    assert_eq!(client.stacks.keys().collect::<Vec<_>>(), [&two]);
    let (mut lying, mut client, [one, two]) = start();
    lying.remove(one, LyingEnd::Joined);
    let crossing = to_b(&lying, two);
    lying.cross(crossing, 0);
    lying.remove(two, LyingEnd::Late);
    client.hears(&lying, A, &[A, B]);
    assert!(client.stacks.is_empty());
}

/// A link with no room is told of what it knows, and of the rest as soon as it has some.
#[test]
fn a_link_without_room_waits_for_whole_chunks() {
    let mut lying = Lying::default();
    lying.put(lies(5, 0, 0), true).unwrap();
    let mut known = KnownLying::default();
    let near = (Some(A), 4);
    let touched = BTreeSet::from([A]);
    assert_eq!(known.follow((&lying, &touched), near, |_| true, false), []);
    heard(&mut lying);
    let quiet = BTreeSet::new();
    let told = known.follow((&lying, &quiet), near, |_| true, true);
    assert!(matches!(told.as_slice(), [LyingEvent::Here(_)]));
}
