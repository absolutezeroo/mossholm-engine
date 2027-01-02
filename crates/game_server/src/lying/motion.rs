//! One tick of the stacks that move (ADR 0091), by the function the clients draw their way with
//! ([`step_lying`]).

use std::collections::BTreeMap;
use std::ops::Bound;

use game_content::items::ItemRegistry;
use game_protocol::LyingId;
use game_sim::{LyingBody, VoxelWorld, collision_in, step_lying};
use game_voxel::motion::LyingMotion;
use game_voxel::{BlockPos, BlockRegistry, ChunkPos};

use super::Lying;

/// One whose way leads into another chunk: it goes there once the item system made it that chunk's
/// ([`Lying::cross`]), else it stays on its side ([`Lying::stop`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Crossing {
    pub id: LyingId,
    pub to: ChunkPos,
    pub body: LyingBody,
}

/// What a tick of motion asks of others.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct Stepped {
    pub crossings: Vec<Crossing>,
    /// Those that moved and came to rest: others like them may be beside them.
    pub rested: Vec<LyingId>,
    /// All that were stepped: what each touches may have changed.
    pub stepped: Vec<LyingId>,
}

/// The chunks nobody held where some would move, looked at again per tick.
const PARKED_LOOKED: usize = 64;

/// Moves those that move, `most` at most, those after the last one moved first. Only where `held` says some
/// client holds the chunk: elsewhere they are parked, and take no turn from the others, until one does.
pub(crate) fn step(
    lying: &mut Lying,
    (world, blocks, items): (&VoxelWorld, &BlockRegistry, &ItemRegistry),
    held: impl Fn(ChunkPos) -> bool,
    most: &mut usize,
) -> Stepped {
    let mut done = Stepped::default();
    unpark(lying, &held);
    if lying.moving.is_empty() {
        return done;
    }
    let turn = after(&lying.moving, lying.stepped, *most);
    *most = most.saturating_sub(turn.len());
    lying.stepped = turn.last().copied();
    for id in turn {
        let Some(lies) = lying.stacks.get_mut(&id) else {
            lying.moving.remove(&id);
            continue;
        };
        let chunk = lies.at.0;
        if !held(chunk) {
            if let Some(told) = lying.moving.remove(&id) {
                lying.parked.entry(chunk).or_default().insert(id, told);
            }
            continue;
        }
        let was = lies.body;
        let mut freed = false;
        if let Some(stuck) = lies.stuck {
            if holds(world, blocks, stuck.cell) {
                if lying.rest(id) {
                    done.rested.push(id);
                }
                continue;
            }
            lies.stuck = None;
            freed = true;
        }
        let kind = lies.kind.and_then(|kind| items.get(kind));
        let motion = kind.map_or(LyingMotion::DEFAULT, |kind| kind.lies);
        // Beside a chunk that is not loaded.
        let Some(now) = step_lying(world, blocks, &was, &motion) else {
            continue;
        };
        done.stepped.push(id);
        if now == was {
            if freed {
                // Told all the same: it no longer points the way it flew.
                let lies = *lies;
                lying.moves(id, &lies);
            }
            if lying.rest(id) {
                done.rested.push(id);
            }
            continue;
        }
        // Only found to be on something, as one that was read: it has not moved.
        if (now.at, now.vel) == (was.at, was.vel) {
            lies.body = now;
            if freed {
                let lies = *lies;
                lying.moves(id, &lies);
            }
            continue;
        }
        let (cell, to) = (was.cell(), now.cell());
        if to.chunk() != chunk {
            done.crossings.push(Crossing {
                id,
                to: to.chunk(),
                body: now,
            });
            continue;
        }
        lies.body = now;
        let lies = *lies;
        if cell != to {
            lying.cells.remove(&(cell, id));
            lying.cells.insert((to, id));
            lying.stir(cell);
            lying.stir(to);
        }
        lying.moves(id, &lies);
    }
    done
}

/// Whether the block in `cell` stops anything, so holds what is stuck in it; one whose chunk is not loaded does until
/// it is.
fn holds(world: &VoxelWorld, blocks: &BlockRegistry, cell: BlockPos) -> bool {
    let Some(block) = world.block(cell) else {
        return true;
    };
    let mut parts = std::iter::once(block).chain(world.second(cell));
    parts.any(|part| {
        let shape = collision_in(world, blocks, part, cell);
        shape.ramp().is_some() || !shape.boxes().is_empty()
    })
}

/// Those parked in the chunks some client holds by now move again.
fn unpark(lying: &mut Lying, held: impl Fn(ChunkPos) -> bool) {
    if lying.parked.is_empty() {
        return;
    }
    let looked = after(&lying.parked, lying.looked, PARKED_LOOKED);
    lying.looked = looked.last().copied();
    for chunk in looked.into_iter().filter(|&chunk| held(chunk)) {
        lying
            .moving
            .extend(lying.parked.remove(&chunk).into_iter().flatten());
    }
}

/// The keys whose turn it is: `most` at most, from the one after `last`, each once.
fn after<K: Copy + Ord, V>(map: &BTreeMap<K, V>, last: Option<K>, most: usize) -> Vec<K> {
    let keys = || map.keys().copied();
    let Some(last) = last else {
        return keys().take(most).collect();
    };
    let after = map.range((Bound::Excluded(last), Bound::Unbounded));
    let before = keys().take_while(|&key| key <= last);
    after
        .map(|(&key, _)| key)
        .chain(before)
        .take(most)
        .collect()
}
