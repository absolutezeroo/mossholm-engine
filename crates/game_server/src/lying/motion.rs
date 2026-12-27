//! One tick of the stacks that move (ADR 0091), by the function the clients draw their way with
//! ([`step_lying`]).

use game_protocol::LyingId;
use game_sim::{LyingBody, VoxelWorld, step_lying};
use game_voxel::{BlockRegistry, ChunkPos};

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

/// Moves those that move, `most` at most, those after the last one moved first. Only where `held` says some
/// client holds the chunk: elsewhere they wait.
pub(crate) fn step(
    lying: &mut Lying,
    (world, blocks): (&VoxelWorld, &BlockRegistry),
    held: impl Fn(ChunkPos) -> bool,
    most: usize,
) -> Stepped {
    let mut done = Stepped::default();
    if lying.moving.is_empty() {
        return done;
    }
    let turn = turn(lying, most);
    lying.stepped = turn.last().copied();
    for &id in &turn {
        let Some(lies) = lying.stacks.get_mut(&id) else {
            lying.moving.remove(&id);
            continue;
        };
        if !held(lies.at.0) {
            continue;
        }
        let was = lies.body;
        // Beside a chunk that is not loaded.
        let Some(now) = step_lying(world, blocks, &was) else {
            continue;
        };
        if now == was {
            if lying.rest(id) {
                done.rested.push(id);
            }
            continue;
        }
        // Only found to be on something, as one that was read: it has not moved.
        if (now.at, now.vel) == (was.at, was.vel) {
            lies.body = now;
            continue;
        }
        let (cell, to) = (was.cell(), now.cell());
        if to.chunk() != lies.at.0 {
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
        }
        lying.moves(id, &lies);
    }
    done.stepped = turn;
    done
}

/// Whose turn it is: `most` at most, from the one after the last, each once.
fn turn(lying: &Lying, most: usize) -> Vec<LyingId> {
    let ids = || lying.moving.keys().copied();
    let Some(last) = lying.stepped else {
        return ids().take(most).collect();
    };
    let after = lying
        .moving
        .range((std::ops::Bound::Excluded(last), std::ops::Bound::Unbounded));
    let before = ids().take_while(|&id| id <= last);
    after.map(|(&id, _)| id).chain(before).take(most).collect()
}
