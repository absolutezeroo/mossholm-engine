//! Placement of a returning player (step S4c-6 of `reports/Player persistence S4c.md`,
//! decision 10): it spawns at its saved feet, marked [`Placing`]; once the cells it needs are
//! loaded, [`place_players`] checks its box. Blocks placed there since the save (by anyone:
//! `try_edit` only checks the boxes of players present) lift it up, at most
//! `player_max_rise_blocks`; still stuck, saved outside the world, next to a chunk the server
//! will never have (quarantined, failed generation), or not placed within
//! `player_load_timeout_ms`, it goes to the spawn point with a `warn`: never stuck for good.
//!
//! Meanwhile the simulation moves it only through loaded terrain: a move that touches an
//! unloaded chunk freezes the player (`game_sim::step_player`), so while its own box waits
//! for a chunk it stays where it was saved; when only the space above it waits (lifting), it
//! may move inside loaded terrain, and the decision is taken at its current position.
//! Placement runs in the tick that integrates a chunk, before the next simulation step.
//! A player restored noclipping (step D5-8c, ADR 0031) is marked with the noclip variant: never
//! lifted ([`place_noclipper`]), but sent to the spawn point next to a chunk that will never
//! load, past the timeout, or out of the world, like anyone.
// ponytail: lifting goes straight up through whatever is above (a floor of a closed base),
// and `Stuck` sends to the spawn point; once areas can be protected (claims), require the
// cells between the feet and the free place to be filled, or push sideways first.

use std::ops::RangeInclusive;

use bevy::prelude::*;
use game_sim::{Blocks, PrevSimPos, SimPos, SimVel, Tick, VoxelWorld, player_aabb};
use game_voxel::{
    Aabb, BlockId, BlockPos, BlockRegistry, ChunkPos, Face, SUB_BLOCK_UNITS, SubBlockPos,
};

use super::join::{JoinLimits, SessionPlayer};
use crate::world::{ChunkGeneration, SpawnPoint};

#[cfg(test)]
mod tests;

/// Default of `player_max_rise_blocks` in `server.ron`: how far up a returning player found
/// inside blocks may be lifted before it goes to the spawn point instead.
pub const DEFAULT_MAX_RISE_BLOCKS: u32 = 16;
/// Range of `player_max_rise_blocks` (0: never lifted, straight to the spawn point).
pub const MAX_RISE_BLOCKS_RANGE: RangeInclusive<u32> = 0..=64;

/// On a player spawned at its saved feet, until [`place_players`] has checked them, with the
/// tick it spawned.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub struct Placing {
    pub since: Tick,
    /// Restored noclipping (step D5-8c, ADR 0031): blocks are where it may be, so it is never
    /// lifted ([`place_noclipper`]); a chunk that will never load, or the timeout, still sends
    /// it to the spawn point (never stuck for good). A rescue (noclip revoked) clears it.
    pub noclip: bool,
}

/// Where a player saved at some feet may stand.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Placement {
    /// A cell of its box (or of the space above, while lifting) is in a chunk not loaded yet.
    Unknown,
    /// Its box is free where it was saved.
    Fits,
    /// Its box is free this many whole blocks higher (blocks placed since the save).
    Lifted(SubBlockPos),
    /// No free place within the rise allowed (or the world's top reached first).
    Stuck,
    /// Its box is not entirely inside the world (the world's bounds changed, or a bad row).
    OutOfWorld,
}

/// Whether a player's box at `feet` is entirely inside the world. Checked on the feet' block
/// first: in the world, its coordinates are far from `i32`'s ends, so the box cannot overflow.
pub(crate) fn in_world(feet: SubBlockPos) -> bool {
    feet.block().is_in_world() && player_aabb(feet).cells().all(|cell| cell.is_in_world())
}

/// Where the player saved at `feet` may stand in `world`, lifted at most `max_rise` blocks
/// (itself at most the end of [`MAX_RISE_BLOCKS_RANGE`]). A cell in a chunk the server will
/// never have (`missing`) is solid: such a chunk never ends the wait.
pub(crate) fn place(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    missing: impl Fn(ChunkPos) -> bool,
    feet: SubBlockPos,
    max_rise: u32,
) -> Placement {
    if !in_world(feet) {
        return Placement::OutOfWorld;
    }
    for rise in 0..=max_rise.min(*MAX_RISE_BLOCKS_RANGE.end()) {
        // `rise` ≤ 64 and `feet` is in the world: no overflow.
        let lift = i32::try_from(rise)
            .unwrap_or(0)
            .saturating_mul(SUB_BLOCK_UNITS);
        let candidate = SubBlockPos::new(feet.x, feet.y.saturating_add(lift), feet.z);
        if !in_world(candidate) {
            // Higher is outside too.
            break;
        }
        match room(world, registry, &missing, player_aabb(candidate)) {
            Room::Wait => return Placement::Unknown,
            Room::Never => return Placement::Stuck,
            Room::Free if rise == 0 => return Placement::Fits,
            Room::Free => return Placement::Lifted(candidate),
            Room::Taken => {}
        }
    }
    Placement::Stuck
}

/// Where a player restored noclipping at `feet` may stand: where it is (`Fits`, blocks
/// included), once every cell of its box is loaded; `Stuck` if one is in a chunk the server
/// will never have (it would freeze there for good: `move_aabb` never moves a box touching an
/// unknown cell); `OutOfWorld` past the world's bounds.
pub(crate) fn place_noclipper(
    world: &VoxelWorld,
    missing: impl Fn(ChunkPos) -> bool,
    feet: SubBlockPos,
) -> Placement {
    if !in_world(feet) {
        return Placement::OutOfWorld;
    }
    for cell in player_aabb(feet).cells() {
        if world.block(cell).is_none() {
            return if missing(cell.chunk()) {
                Placement::Stuck
            } else {
                Placement::Unknown
            };
        }
    }
    Placement::Fits
}

/// What a player's box at a candidate position finds.
enum Room {
    /// No block's collision box overlaps it.
    Free,
    /// One does (a lift may find room above).
    Taken,
    /// A cell it needs is in a chunk not loaded yet.
    Wait,
    /// A cell under its feet whose rising box it could meet is in a chunk the server will never
    /// have: the simulation would freeze it there (`move_aabb` never reads an unknown cell as
    /// air) and lifting it would only let it fall back (review of B3-3).
    Never,
}

/// What `aabb` finds, with the simulation's own rule (`game_sim::block_collides`, step B3-3: a
/// player saved standing on a bottom half fits on it, a box rising from the cell below
/// counts). Cells outside the world are solid, as in the simulation's collisions, and so are
/// those of a chunk the server will never have.
fn room(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    missing: &impl Fn(ChunkPos) -> bool,
    aabb: Aabb,
) -> Room {
    for cell in aabb.cells() {
        if !cell.is_in_world() {
            return Room::Taken;
        }
        match world.block(cell) {
            None if missing(cell.chunk()) => return Room::Taken,
            None => return Room::Wait,
            // A block forming corners is judged once the neighbours its corner reads are
            // known (step B3-6b, review): one that will never load counts as none.
            Some(block) if corner_unknown(world, registry, missing, block, cell) => {
                return Room::Wait;
            }
            Some(block) if game_sim::block_collides(world, registry, block, cell, aabb) => {
                return Room::Taken;
            }
            Some(_) => {}
        }
    }
    for cell in game_sim::rising_cells(aabb) {
        match world.block(cell) {
            None if missing(cell.chunk()) => return Room::Never,
            None => return Room::Wait,
            Some(block) if game_sim::block_collides(world, registry, block, cell, aabb) => {
                return Room::Taken;
            }
            Some(_) => {}
        }
    }
    Room::Free
}

/// Whether `block` in `cell` takes its shape from its neighbours (a corner, a connected block's
/// arms) and a horizontal neighbour it reads is not loaded yet (one in a chunk the server will
/// never have counts as known: none).
fn corner_unknown(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    missing: &impl Fn(ChunkPos) -> bool,
    block: BlockId,
    cell: BlockPos,
) -> bool {
    registry.derives_from_neighbours(block)
        && [Face::NegX, Face::PosX, Face::NegZ, Face::PosZ]
            .into_iter()
            .map(|face| face.neighbor(cell))
            .any(|next| world.block(next).is_none() && !missing(next.chunk()))
}

/// What to do with a player once [`place`] answered: leave it, move it there, or wait for
/// its chunks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Settle {
    Stay,
    MoveTo(SubBlockPos),
    Wait,
}

/// The decision for `placement`: an unknown cell waits until `timed_out`, then, like a box
/// stuck past the rise or out of the world, goes to `spawn`.
pub(crate) fn settle(placement: Placement, spawn: SubBlockPos, timed_out: bool) -> Settle {
    match placement {
        Placement::Unknown if !timed_out => Settle::Wait,
        Placement::Fits => Settle::Stay,
        Placement::Lifted(feet) => Settle::MoveTo(feet),
        Placement::Unknown | Placement::Stuck | Placement::OutOfWorld => Settle::MoveTo(spawn),
    }
}

/// Places every player marked [`Placing`] whose cells are known: left where it was saved if
/// its box is free, lifted out of blocks placed since, or moved to the spawn point (one `warn`
/// naming the player) when stuck or not placed within the join timeout. Runs after the chunks
/// of the tick are integrated and the joins spawned, before anything reads the players'
/// positions.
#[expect(clippy::too_many_arguments, reason = "a system's parameters")]
pub(crate) fn place_players(
    mut players: Query<
        '_,
        '_,
        (
            Entity,
            &SessionPlayer,
            &Placing,
            &mut SimPos,
            &mut PrevSimPos,
            &mut SimVel,
        ),
    >,
    world: Res<'_, VoxelWorld>,
    blocks: Res<'_, Blocks>,
    generation: Res<'_, ChunkGeneration>,
    spawn: Res<'_, SpawnPoint>,
    limits: Res<'_, JoinLimits>,
    tick: Res<'_, Tick>,
    mut commands: Commands<'_, '_>,
) {
    for (entity, session, placing, mut pos, mut prev, mut vel) in &mut players {
        let player_id = session.player.get();
        let missing = |chunk: ChunkPos| generation.missing(chunk);
        let placement = if placing.noclip {
            place_noclipper(&world, missing, pos.0)
        } else {
            place(&world, &blocks.0, missing, pos.0, limits.max_rise_blocks)
        };
        let timed_out = tick.0.wrapping_sub(placing.since.0) >= limits.load_timeout_ticks;
        match settle(placement, spawn.0, timed_out) {
            Settle::Wait => continue,
            Settle::Stay => {}
            Settle::MoveTo(feet) => {
                if matches!(placement, Placement::Lifted(_)) {
                    debug!(player_id, "a player was lifted out of blocks");
                } else {
                    warn!(
                        player_id,
                        ?placement,
                        "a player's position cannot be used (returning, or its noclip revoked \
                         inside blocks): moved to the spawn point"
                    );
                }
                pos.0 = feet;
                prev.0 = feet;
                vel.0 = SubBlockPos::new(0, 0, 0);
            }
        }
        commands.entity(entity).remove::<Placing>();
    }
}
