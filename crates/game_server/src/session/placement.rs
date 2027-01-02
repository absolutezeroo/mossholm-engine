//! Placement of a player that joins (step S4c-6 of `reports/Player persistence S4c.md`,
//! decision 10): a returning one spawns at its saved feet, a new one at the spawn point, both
//! marked [`Placing`]; once the cells it needs are loaded, [`place_players`] checks its box.
//! Blocks placed there since the save (by anyone: `try_edit` only checks the boxes of players
//! present) lift it up, at most `player_max_rise_blocks`; still stuck, saved outside the world,
//! next to a chunk the server will never have (quarantined, failed generation), or not placed
//! within `player_load_timeout_ms`, it goes to the spawn point with a `warn`: never stuck for
//! good.
//!
//! The spawn point is the generated ground, whatever was built there since: a player put there,
//! new or sent back, is checked there too ([`Placing::at_spawn`]). There is nowhere left to send
//! it, so it is lifted as far as it takes, onto the build. A build that fills every chunk its
//! streaming loads above the spawn point (over a hundred blocks by default) leaves it there once
//! timed out, with a `warn`: it can still dig its way out.
//!
//! Meanwhile the simulation moves it only through loaded terrain: a move that touches an
//! unloaded chunk freezes the player (`game_sim::step_player`), so while its own box waits
//! for a chunk it stays where it was saved; when only the space above it waits (lifting), it
//! may move inside loaded terrain, and the decision is taken at its current position.
//! Placement runs in the tick that integrates a chunk, before the next simulation step.
//! A player is saved without its posture (ADR 0055): one that only fits low where it was saved
//! comes back low ([`place_held`]), or leaving under a low ceiling would be a way through it.
//! A player restored noclipping (ADR 0031) is marked with the noclip variant: never
//! lifted ([`place_noclipper`]), but sent to the spawn point next to a chunk that will never
//! load, past the timeout, or out of the world, like anyone.
// ponytail: lifting goes straight up through whatever is above (a floor of a closed base),
// and `Stuck` sends to the spawn point; once areas can be protected (claims), require the
// cells between the feet and the free place to be filled, or push sideways first.

use game_persistence::RealmId;
use std::ops::RangeInclusive;

use bevy::prelude::*;
use game_sim::{
    Blocks, Bodies, BodyMotion, BodyState, Posture, PrevSimPos, SimPos, SimVel, Tick, VoxelWorld,
};
use game_voxel::{
    Aabb, BlockId, BlockPos, BlockRegistry, ChunkPos, Face, SUB_BLOCK_UNITS, SubBlockPos,
};

use super::limits::JoinLimits;
use super::sessions::SessionPlayer;
use crate::realm::{InRealm, RealmBlocks, RealmChunk, Realms};
use crate::world::{ChunkGeneration, SpawnPoint};

#[cfg(test)]
mod tests;

/// Default of `player_max_rise_blocks` in `server.ron`: how far up a returning player found
/// inside blocks may be lifted before it goes to the spawn point instead.
pub const DEFAULT_MAX_RISE_BLOCKS: u32 = 16;
/// Range of `player_max_rise_blocks` (0: never lifted, straight to the spawn point).
pub const MAX_RISE_BLOCKS_RANGE: RangeInclusive<u32> = 0..=64;

/// On a player just spawned or moved to the spawn point, until [`place_players`] has checked
/// where it stands, with the tick it was put there.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub struct Placing {
    pub since: Tick,
    /// Restored noclipping (ADR 0031): blocks are where it may be, so it is never
    /// lifted ([`place_noclipper`]); a chunk that will never load, or the timeout, still sends
    /// it to the spawn point (never stuck for good). A rescue (noclip revoked) clears it.
    pub noclip: bool,
    /// Put at the spawn point (a new player, or one sent there): lifted as far as it takes.
    pub at_spawn: bool,
}

/// Beside [`Placing`] on a player a script moved: where it is put is the position to keep,
/// should it leave before it is placed.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub struct Teleported;

/// What moves a player that is in the world to `feet`: placed there as one who joins is, once the land around is loaded
/// (`mark`), and saved there until then.
pub(crate) fn put_at(
    feet: SubBlockPos,
    mark: Placing,
) -> (SimPos, PrevSimPos, SimVel, Placing, Teleported) {
    (
        SimPos(feet),
        PrevSimPos(feet),
        SimVel(SubBlockPos::new(0, 0, 0)),
        mark,
        Teleported,
    )
}

impl Placing {
    /// The mark of a player put at a place since `since`, which may be built over.
    pub(crate) fn at_place(since: Tick) -> Self {
        Self {
            since,
            noclip: false,
            at_spawn: false,
        }
    }

    /// The mark of a player put at the spawn point at `since`.
    pub fn at_spawn(since: Tick) -> Self {
        Self {
            since,
            noclip: false,
            at_spawn: true,
        }
    }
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

/// Whether `body`'s box at `feet` is entirely inside the world. Checked on the feet' block
/// first: in the world, its coordinates are far from `i32`'s ends, so the box cannot overflow.
pub(crate) fn in_world(body: &BodyMotion, feet: SubBlockPos) -> bool {
    feet.block().is_in_world() && body.aabb(feet).cells().all(|cell| cell.is_in_world())
}

/// Whether the box of any posture of `whole` at `feet` is entirely inside the world.
pub(crate) fn any_in_world(whole: &BodyMotion, feet: SubBlockPos) -> bool {
    in_world(whole, feet)
        || Posture::OTHERS
            .into_iter()
            .any(|posture| in_world(&whole.held(posture), feet))
}

/// Where `body` at `feet` may stand in `world`, lifted at most `max_rise` blocks, and never
/// past the world's top (which bounds the search, whatever a caller passes). A cell in a chunk
/// the server will never have (`missing`) is solid: such a chunk never ends the wait.
pub(crate) fn place(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    body: &BodyMotion,
    missing: impl Fn(ChunkPos) -> bool,
    feet: SubBlockPos,
    max_rise: u32,
) -> Placement {
    if !in_world(body, feet) {
        return Placement::OutOfWorld;
    }
    for rise in 0..=max_rise {
        // Saturated, a candidate is out of the world, which ends the search.
        let lift = i32::try_from(rise)
            .unwrap_or(i32::MAX)
            .saturating_mul(SUB_BLOCK_UNITS);
        let candidate = SubBlockPos::new(feet.x, feet.y.saturating_add(lift), feet.z);
        if !in_world(body, candidate) {
            // Higher is outside too.
            break;
        }
        match room(world, registry, &missing, body.aabb(candidate)) {
            Room::Wait => return Placement::Unknown,
            Room::Never => return Placement::Stuck,
            Room::Free if rise == 0 => return Placement::Fits,
            Room::Free => return Placement::Lifted(candidate),
            Room::Taken => {}
        }
    }
    Placement::Stuck
}

/// The first posture of `whole` (a body as `Bodies::motion` gives it) that `at` finds to fit,
/// standing first; else the first it cannot tell of yet; else standing.
fn first_fit(whole: &BodyMotion, at: impl Fn(&BodyMotion) -> Placement) -> (Posture, Placement) {
    let mut found = (Posture::Standing, at(whole));
    for posture in Posture::OTHERS {
        let body = whole.held(posture);
        if found.1 == Placement::Fits {
            break;
        }
        if body == *whole {
            continue;
        }
        let placement = at(&body);
        if placement == Placement::Fits
            || (placement == Placement::Unknown && found.1 != Placement::Unknown)
        {
            found = (posture, placement);
        }
    }
    found
}

/// Where `whole` at `feet` may stand, and in which posture: where it is in the first of its
/// postures that fits ([`first_fit`]), before any lift, whose cells may still be loading; else
/// standing, lifted ([`place`]). It takes the posture while it waits too: in a standing box over
/// blocks it could rise into them.
pub(crate) fn place_held(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    whole: &BodyMotion,
    missing: impl Fn(ChunkPos) -> bool,
    feet: SubBlockPos,
    max_rise: u32,
) -> (Posture, Placement) {
    let there = first_fit(whole, |body| {
        place(world, registry, body, &missing, feet, 0)
    });
    if matches!(there.1, Placement::Fits | Placement::Unknown) {
        return there;
    }
    let lifted = place(world, registry, whole, missing, feet, max_rise);
    (Posture::Standing, lifted)
}

/// The posture `whole` may take at `feet` as it is there, standing first; `None` when none fits, or
/// a cell it needs is not loaded.
pub(crate) fn posture_at(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    whole: &BodyMotion,
    feet: SubBlockPos,
) -> Option<Posture> {
    let (posture, placement) = first_fit(whole, |body| {
        place(world, registry, body, |_| false, feet, 0)
    });
    (placement == Placement::Fits).then_some(posture)
}

/// Where a player restored noclipping at `feet` may stand: where it is (`Fits`, blocks
/// included), once every cell of its box is loaded; `Stuck` if one is in a chunk the server
/// will never have (it would freeze there for good: `move_aabb` never moves a box touching an
/// unknown cell); `OutOfWorld` past the world's bounds.
pub(crate) fn place_noclipper(
    world: &VoxelWorld,
    body: &BodyMotion,
    missing: impl Fn(ChunkPos) -> bool,
    feet: SubBlockPos,
) -> Placement {
    if !in_world(body, feet) {
        return Placement::OutOfWorld;
    }
    for cell in body.aabb(feet).cells() {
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

/// What `aabb` finds, with the simulation's own rule (`game_sim::block_collides`: a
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
            // known (review): one that will never load counts as none.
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

/// What to do with a player once [`place`] answered.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Settle {
    /// It stands free.
    Stay,
    /// It stands free there.
    MoveTo(SubBlockPos),
    /// It cannot stay: to the spawn point, where it must be placed again
    /// ([`Placing::at_spawn`]).
    ToSpawn,
    /// Its chunks are not loaded yet.
    Wait,
}

/// The decision for `placement`: an unknown cell waits until `timed_out`, then, like a box
/// stuck past the rise or out of the world, goes to the spawn point.
pub(crate) fn settle(placement: Placement, timed_out: bool) -> Settle {
    match placement {
        Placement::Unknown if !timed_out => Settle::Wait,
        Placement::Fits => Settle::Stay,
        Placement::Lifted(feet) => Settle::MoveTo(feet),
        Placement::Unknown | Placement::Stuck | Placement::OutOfWorld => Settle::ToSpawn,
    }
}

/// Places every player marked [`Placing`] whose cells are known, in its realm: left where it is if its box is
/// free, lifted out of blocks placed there, or moved to the spawn point (one `warn` naming the
/// player) when stuck or not placed within the join timeout, and placed there at once if its
/// chunks are loaded. Runs after the chunks of the tick are integrated and the joins spawned,
/// before anything reads the players' positions.
#[expect(clippy::too_many_arguments, reason = "a system's parameters")]
pub(crate) fn place_players(
    mut players: Query<
        '_,
        '_,
        (
            Entity,
            &SessionPlayer,
            Option<&mut BodyState>,
            &mut Placing,
            &mut SimPos,
            &mut PrevSimPos,
            &mut SimVel,
            &InRealm,
        ),
    >,
    lands: Realms<'_, '_, (&'static RealmBlocks, &'static SpawnPoint)>,
    blocks: Res<'_, Blocks>,
    bodies: Res<'_, Bodies>,
    generation: Res<'_, ChunkGeneration>,
    limits: Res<'_, JoinLimits>,
    tick: Res<'_, Tick>,
    mut commands: Commands<'_, '_>,
) {
    let decide = |realm: RealmId, body: &BodyMotion, mark: Placing, feet: SubBlockPos| {
        let missing = |pos: ChunkPos| generation.missing(RealmChunk::new(realm, pos));
        let world = lands.get(realm).map(|(world, _)| world)?;
        let (posture, placement) = if mark.noclip {
            first_fit(body, |body| place_noclipper(world, body, missing, feet))
        } else if mark.at_spawn {
            // Onto what was built there, not into a gap of it.
            let placement = place(world, &blocks.0, body, missing, feet, u32::MAX);
            (Posture::Standing, placement)
        } else {
            let max_rise = limits.max_rise_blocks;
            place_held(world, &blocks.0, body, missing, feet, max_rise)
        };
        let timed_out = tick.0.wrapping_sub(mark.since.0) >= limits.load_timeout_ticks;
        Some((posture, placement, settle(placement, timed_out)))
    };
    for (entity, session, state, mut placing, mut pos, mut prev, mut vel, &InRealm(realm)) in
        &mut players
    {
        let player_id = session.player.get();
        let body = bodies.motion(state.as_deref());
        let (mut mark, mut feet) = (*placing, pos.0);
        let Some((mut posture, mut placement, mut settled)) = decide(realm, body, mark, feet)
        else {
            continue;
        };
        if settled == Settle::ToSpawn
            && !mark.at_spawn
            && let Some((_, spawn)) = lands.get(realm)
        {
            warn!(
                player_id,
                ?placement,
                "a player's position cannot be used (returning, or its noclip revoked inside \
                 blocks): moved to the spawn point"
            );
            (mark, feet) = (Placing::at_spawn(*tick), spawn.0);
            (posture, placement, settled) =
                decide(realm, body, mark, feet).unwrap_or((posture, placement, settled));
        }
        match settled {
            Settle::Wait | Settle::Stay => {}
            Settle::MoveTo(free) => {
                debug!(player_id, "a player was lifted out of blocks");
                feet = free;
            }
            Settle::ToSpawn => warn!(
                player_id,
                ?placement,
                "no free place over the spawn point: a player is left there"
            ),
        }
        if feet != pos.0 {
            pos.0 = feet;
            prev.0 = feet;
            vel.0 = SubBlockPos::new(0, 0, 0);
        }
        if let Some(mut state) = state {
            let held = BodyState { posture, ..*state };
            state.set_if_neq(held);
        }
        if settled == Settle::Wait {
            placing.set_if_neq(mark);
        } else {
            commands.entity(entity).remove::<(Placing, Teleported)>();
        }
    }
}
