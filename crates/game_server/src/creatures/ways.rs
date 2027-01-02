//! The ways creatures ask for ([`super::mind::Asked`]), looked for on threads of their own from a snapshot of the
//! chunks around, never in the tick (INV-09): a search may read thousands of places. The answer comes some ticks
//! later, to a creature that stands meanwhile; one that no longer waits for it does not hear of it.

use crate::realm::{RealmBlocks, Realms, Turns};
use std::collections::{BTreeMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{Task, TaskPool, TaskPoolBuilder};
use game_persistence::RealmId;
use game_profiler::{Measure, Pool};
use game_protocol::CreatureId;
use game_sim::{Blocks, Bodies, BodyMotion, VoxelWorld};
use game_voxel::{BlockRegistry, ChunkPos};
use game_work::Kind;

use super::mind::Asked;
use super::paths::{Found, region, search};
use super::way::{Around, Ground};
use super::{CreatureLimits, Creatures, Kinds};
use crate::world::WorkPlaces;

/// The searches, for the profiler.
static THREADS: Pool = Pool::new("creature ways");
static SEARCH: Measure = Measure::new("creatures.search_way");

/// How many ticks' worth of searches may be looked for at once: past it, the others wait to begin.
pub(super) const TICKS_AT_ONCE: usize = 4;

/// The searches under way, of the creatures of every realm: one pool, and one bound of a tick.
#[derive(Resource, Default)]
pub(super) struct Ways {
    /// One for each creature at most, with the number it asked it by: a creature's own number is its realm's. Before
    /// the pool: dropped first.
    looked_for: BTreeMap<(RealmId, CreatureId), (u32, Task<Found>)>,
    /// Which realm begins one first.
    turns: Turns,
    /// The blocks of the world, for the threads.
    blocks: Option<Arc<BlockRegistry>>,
    pool: Option<TaskPool>,
}

/// A search with all it reads.
struct Search {
    world: VoxelWorld,
    blocks: Arc<BlockRegistry>,
    body: BodyMotion,
    ground: Arc<Ground>,
    asked: Asked,
    most: usize,
}

impl Search {
    fn run(&self) -> Found {
        let _scope = SEARCH.scope();
        let around = Around {
            world: &self.world,
            blocks: &self.blocks,
            body: &self.body,
            ground: &self.ground,
        };
        search(&around, self.asked.from, self.asked.goal, self.most)
    }
}

/// The chunks of `world` from the corner `low` to the corner `high`, both included, shared with it.
pub(super) fn snapshot(world: &VoxelWorld, (low, high): (ChunkPos, ChunkPos)) -> VoxelWorld {
    let mut part = VoxelWorld::default();
    let columns = (low.x..=high.x).flat_map(|x| (low.z..=high.z).map(move |z| (x, z)));
    for (x, z) in columns {
        for y in low.y..=high.y {
            let at = ChunkPos::new(x, y, z);
            let Some(chunk) = world.shared_chunk(at) else {
                continue;
            };
            match world.second_layer(at) {
                Some(seconds) => {
                    part.insert_chunk_with_parts(at, Arc::clone(chunk), Arc::clone(seconds));
                }
                None => {
                    part.insert_chunk(at, Arc::clone(chunk));
                }
            }
            if let Some(fluids) = world.fluid_layer(at) {
                part.insert_fluid_layer(at, Arc::clone(fluids));
            }
        }
    }
    part
}

/// Tells the creatures what was found since the last tick, then begins what they asked for, the longest waiting
/// first, one of each realm in turn.
pub(super) fn look_for_ways(
    mut realms: Realms<'_, '_, (&'static RealmBlocks, &'static mut Creatures)>,
    (blocks, bodies): (Res<'_, Blocks>, Res<'_, Bodies>),
    (kinds, limits, places): (Res<'_, Kinds>, Res<'_, CreatureLimits>, Res<'_, WorkPlaces>),
    ways: ResMut<'_, Ways>,
) {
    let ways = ways.into_inner();
    let open = realms.numbers();
    // A realm that opens again begins the numbers of its creatures again.
    (ways.looked_for).retain(|(realm, _), _| open.contains(realm));
    let asking: Vec<(RealmId, CreatureId)> = ways.looked_for.keys().copied().collect();
    for (realm, id) in asking {
        // Polled once; a finished task must not be polled again: removed below.
        let answer = ways
            .looked_for
            .get_mut(&(realm, id))
            .and_then(|(number, task)| Some((*number, check_ready(task)?)));
        if let Some((number, found)) = answer {
            ways.looked_for.remove(&(realm, id));
            if let Some((_, mut creatures)) = realms.get_mut(realm) {
                (creatures.bypass_change_detection()).found(id, number, found);
            }
        }
    }

    if blocks.is_changed() {
        ways.blocks = None;
    }
    let at_once = TICKS_AT_ONCE * limits.ways_per_tick;
    let mut left = limits.ways_per_tick;
    let mut turns = VecDeque::from(ways.turns.of(&realms));
    while left > 0
        && ways.looked_for.len() < at_once
        && let Some(realm) = turns.pop_front()
    {
        let Some((world, mut creatures)) = realms.get_mut(realm) else {
            continue;
        };
        let asked = creatures
            .bypass_change_detection()
            .next_asked(&kinds, &bodies);
        // One that asks for nothing more has no other turn.
        let Some((id, body, kind, asked)) = asked else {
            continue;
        };
        turns.push_back(realm);
        left -= 1;
        let search = Search {
            world: snapshot(world, region(asked.from, &asked.goal)),
            blocks: Arc::clone(
                (ways.blocks).get_or_insert_with(|| Arc::new(BlockRegistry::clone(&blocks))),
            ),
            body,
            ground: Arc::clone(&kind.rules.ground),
            asked,
            most: limits.way_places,
        };
        let work = async move {
            // A panic fails this way, not the server.
            catch_unwind(AssertUnwindSafe(|| search.run())).unwrap_or_else(|_| {
                error!("the search of a creature's way panicked");
                Found::Nowhere
            })
        };
        let pool = pool(&mut ways.pool, limits.way_threads);
        let work = THREADS.track(work);
        let task = pool.spawn(places.0.run(Kind::Ways, pool.thread_num(), work));
        // Another it asked for before is given up: dropped, it is cancelled.
        ways.looked_for.insert((realm, id), (asked.number, task));
    }
}

/// The pool in `slot`, built with `threads` threads at the first call.
fn pool(slot: &mut Option<TaskPool>, threads: usize) -> &TaskPool {
    slot.get_or_insert_with(|| {
        let pool = TaskPoolBuilder::new()
            .num_threads(threads)
            .thread_name("creature ways".to_owned())
            .build();
        info!(threads = pool.thread_num(), "creature ways pool started");
        THREADS.set_threads(pool.thread_num());
        pool
    })
}

#[cfg(test)]
mod tests;
