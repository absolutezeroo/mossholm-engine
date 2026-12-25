//! Movement abilities from rights (ADR 0026 and ADR 0031, step D5-5d): a player flies iff its
//! link's effective capabilities ([`Rights`]) hold `mossholm.fly` (a cheat: held by nobody, the
//! owner included, where the world forbids cheats), up to its rights' fly speed quota. Set at
//! spawn (`join.rs`, which also restores a player saved flying only if it may still fly), then
//! kept in step by [`follow_rights`] whenever the link's rights change (a command, a grant
//! that ended): a change applies at once, never at the next login. `MoveAbilities` is
//! replicated and predicted, so the client follows without code of its own; a player that
//! loses `mossholm.fly` while flying simply stops flying (`game_sim` honours the fly bit only with
//! the ability).
//!
//! Noclip (ADR 0031, step D5-8b): `mossholm.noclip` gives `MoveAbilities::noclip`. A player that
//! loses noclip (or the flight it needs) while noclipping inside blocks is rescued in the
//! same pass, before the next simulation step (ADR 0031: "in the same tick"): `placement`'s
//! rule lifts it out (up to `player_max_rise_blocks`) or sends it to the spawn point. It is
//! marked [`Placing`], for `place_players` to finish at the next tick, in two cases: at the
//! spawn point, where something may be built, and while a chunk it needs is not loaded (an
//! existing mark then keeps its start, so the timeout is never restarted).

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_sim::{
    Blocks, Bodies, BodyState, MoveAbilities, MoveState, PrevSimPos, SimPos, SimVel, Tick,
    VoxelWorld, overlaps_solid,
};
use game_voxel::SubBlockPos;
use lightyear::prelude::ControlledBy;

use super::SessionPlayer;
use super::join::JoinLimits;
use super::placement::{Placing, Settle, place, settle};
use crate::commands::{Rights, ServerRights};
use crate::roles::{FLY, NOCLIP};
use crate::world::{ChunkGeneration, SpawnPoint};

/// The movement abilities `rights` give: flight at the rights' quota with `mossholm.fly`, else
/// the default abilities (no flight, the base level: the quota of a player who may not fly is
/// never sent); noclip with `mossholm.noclip` (inert without flight).
pub fn move_abilities(server: &ServerRights, rights: &Rights) -> MoveAbilities {
    let holds = |name: &str| {
        server
            .capabilities
            .id(name)
            .is_some_and(|id| rights.capabilities.contains(id))
    };
    let noclip = holds(NOCLIP);
    if holds(FLY) {
        MoveAbilities {
            fly: true,
            max_fly_speed: rights.max_fly_speed,
            noclip,
        }
    } else {
        MoveAbilities {
            noclip,
            ..MoveAbilities::default()
        }
    }
}

/// Whether a player in `state` at `pos`, now with `abilities`, must be rescued: it noclipped
/// on its last tick, may no longer (noclip or the flight it needs revoked), and overlaps a
/// solid or unknown cell (`game_sim::overlaps_solid`; without the world, assumed inside).
fn needs_rescue(
    state: &MoveState,
    abilities: &MoveAbilities,
    inside: impl FnOnce() -> bool,
) -> bool {
    state.noclipping() && !(abilities.noclip && abilities.fly) && inside()
}

/// What the rescue reads: the world, its blocks, which chunks will never load, the spawn
/// point, the players' bodies, the rise allowed and the tick. Each optional: a server always has them; without one
/// (a test), the player is marked [`Placing`] and left to `place_players`.
#[derive(SystemParam)]
pub(crate) struct Rescue<'w> {
    world: Option<Res<'w, VoxelWorld>>,
    blocks: Option<Res<'w, Blocks>>,
    bodies: Option<Res<'w, Bodies>>,
    generation: Option<Res<'w, ChunkGeneration>>,
    spawn: Option<Res<'w, SpawnPoint>>,
    limits: Option<Res<'w, JoinLimits>>,
    tick: Option<Res<'w, Tick>>,
}

impl Rescue<'_> {
    /// What is left of `abilities` in a player of `body`.
    fn within(&self, body: Option<&BodyState>, abilities: MoveAbilities) -> MoveAbilities {
        self.bodies
            .as_ref()
            .map_or(abilities, |bodies| abilities.within(bodies.motion(body)))
    }

    /// Whether a player of `body` at `feet` overlaps a solid or unknown cell (without the world,
    /// assumed inside).
    fn inside(&self, body: Option<&BodyState>, feet: SubBlockPos) -> bool {
        match (&self.world, &self.blocks, &self.bodies) {
            (Some(world), Some(blocks), Some(bodies)) => {
                overlaps_solid(world, &blocks.0, bodies.of(body).aabb(feet))
            }
            _ => true,
        }
    }

    /// Where a player of `body` at `feet` goes now: placement's rule, never timed out here (an unknown
    /// cell waits, marked [`Placing`]).
    fn settle(&self, body: Option<&BodyState>, feet: SubBlockPos) -> Settle {
        let (Some(world), Some(blocks), Some(bodies), Some(generation), Some(limits)) = (
            &self.world,
            &self.blocks,
            &self.bodies,
            &self.generation,
            &self.limits,
        ) else {
            return Settle::Wait;
        };
        let missing = |chunk| generation.missing(chunk);
        let placement = place(
            world,
            &blocks.0,
            &bodies.of(body),
            missing,
            feet,
            limits.max_rise_blocks,
        );
        settle(placement, false)
    }

    fn tick(&self) -> Tick {
        self.tick.as_deref().copied().unwrap_or_default()
    }
}

/// The player's body, moved by a rescue.
type Body<'a> = (
    &'a MoveState,
    &'a mut SimPos,
    &'a mut PrevSimPos,
    &'a mut SimVel,
    Option<&'a BodyState>,
    Option<&'a Placing>,
);

/// Recomputes the [`MoveAbilities`] of each player whose link's [`Rights`] changed since the
/// last run (inserted at spawn, replaced by a command or at a grant's end). Nothing to do on a
/// tick without a change; on one with, one pass over the players (bounded by who is online,
/// never by the world). A value unchanged is not written, so nothing is replicated for it. A
/// player losing noclip inside blocks is rescued at once (see the module).
pub(crate) fn follow_rights(
    changed: Query<'_, '_, (), Changed<Rights>>,
    links: Query<'_, '_, Ref<'_, Rights>>,
    server: Option<Res<'_, ServerRights>>,
    rescue: Rescue<'_>,
    mut players: Query<
        '_,
        '_,
        (
            Entity,
            &SessionPlayer,
            &ControlledBy,
            &mut MoveAbilities,
            Option<Body<'_>>,
        ),
    >,
    mut commands: Commands<'_, '_>,
) {
    if changed.is_empty() {
        return;
    }
    // Rights without the server's: never (they are computed from it).
    let Some(server) = server else {
        return;
    };
    for (entity, session, owner, mut abilities, body) in &mut players {
        let Ok(rights) = links.get(owner.owner) else {
            continue;
        };
        if !rights.is_changed() {
            continue;
        }
        let next = move_abilities(&server, &rights);
        if let Some((state, mut pos, mut prev, mut vel, held, placing)) = body
            && needs_rescue(state, &rescue.within(held, next), || {
                rescue.inside(held, pos.0)
            })
        {
            let player_id = session.player.get();
            // A restored noclipper's mark, if any, is an ordinary one from now on: it never keeps
            // a player in blocks again.
            let ordinary = placing.map(|placing| Placing {
                noclip: false,
                ..*placing
            });
            let (feet, mark) = match rescue.settle(held, pos.0) {
                Settle::Stay => (pos.0, ordinary),
                Settle::MoveTo(feet) => (feet, ordinary),
                // Without the spawn point (a test), left to placement where it is.
                Settle::ToSpawn => (
                    rescue.spawn.as_ref().map_or(pos.0, |spawn| spawn.0),
                    Some(Placing::at_spawn(rescue.tick())),
                ),
                // An existing mark keeps its start: its timeout never restarts.
                Settle::Wait => (
                    pos.0,
                    ordinary.or_else(|| {
                        Some(Placing {
                            since: rescue.tick(),
                            noclip: false,
                            at_spawn: false,
                        })
                    }),
                ),
            };
            if feet != pos.0 {
                debug!(player_id, "noclip revoked inside blocks: moved out");
                pos.0 = feet;
                prev.0 = feet;
                vel.0 = SubBlockPos::new(0, 0, 0);
            }
            if let Some(mark) = mark
                && placing != Some(&mark)
            {
                commands.entity(entity).insert(mark);
            }
        }
        abilities.set_if_neq(next);
    }
}

#[cfg(test)]
mod tests;
