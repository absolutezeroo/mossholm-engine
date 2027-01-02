//! Movement abilities from rights and modes (ADR 0026, ADR 0031 and ADR 0099): a player flies iff its
//! link's effective capabilities ([`Rights`]) hold `mossholm.fly` (a cheat: held by nobody, the
//! owner included, where the world forbids cheats), up to its rights' fly speed quota, or its mode has it
//! fly, up to the mode's own; the larger of the two. Set at
//! spawn (`join.rs`, which also restores a player saved flying only if it may still fly), then
//! kept in step by [`follow_rights`] whenever the link's rights change (a command, a grant
//! that ended) or its mode does: a change applies at once, never at the next login. `MoveAbilities` is
//! replicated and predicted, so the client follows without code of its own; a player that
//! loses the ability while flying simply stops flying (`game_sim` honours the fly bit only with
//! it), and the fall that follows does it no harm: it did not choose to fall.
//!
//! Noclip (ADR 0031): `mossholm.noclip` gives `MoveAbilities::noclip`. A player that
//! loses noclip (or the flight it needs) while noclipping inside blocks is rescued in the
//! same pass, before the next simulation step (ADR 0031: "in the same tick"): `placement`'s
//! rule lifts it out (up to `player_max_rise_blocks`) or sends it to the spawn point. It is
//! marked [`Placing`], for `place_players` to finish at the next tick, in two cases: at the
//! spawn point, where something may be built, and while a chunk it needs is not loaded (an
//! existing mark then keeps its start, so the timeout is never restarted).
//!
//! Another body (ADR 0055): `mossholm.body` gives `/body`. A player that loses it has the players'
//! body again in the same pass, in the posture that fits where it is; where none does, it is
//! rescued as above.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_persistence::RealmId;
use game_sim::{
    Blocks, Bodies, BodyState, MoveAbilities, MoveState, PlayModes, PlayerMode, PrevSimPos, SimPos,
    SimVel, Tick, abilities_in, overlaps_solid,
};
use game_voxel::SubBlockPos;
use lightyear::prelude::ControlledBy;

use crate::gauges::PlayerGauges;
use crate::realm::{InRealm, RealmBlocks, RealmChunk, Realms};
use crate::rights::{Rights, ServerRights};
use crate::roles::{BODY, FLY, NOCLIP};
use crate::session::placement::{Settle, place, settle};
use crate::session::{JoinLimits, Placing, SessionPlayer, posture_at};
use crate::trail::PlayerTrail;
use crate::world::{ChunkGeneration, SpawnPoint};

/// The movement abilities `rights` give: flight at the rights' quota with `mossholm.fly`, else
/// the default abilities (no flight, the base level: the quota of a player who may not fly is
/// never sent); noclip with `mossholm.noclip` (inert without flight). What the player's mode adds is
/// `game_sim::abilities_in`'s.
pub fn move_abilities(server: &ServerRights, rights: &Rights) -> MoveAbilities {
    let noclip = holds(server, rights, NOCLIP);
    if holds(server, rights, FLY) {
        MoveAbilities {
            fly: true,
            max_fly_speed: rights.max_fly_speed,
            noclip,
            inert: false,
            aloft: false,
        }
    } else {
        MoveAbilities {
            noclip,
            ..MoveAbilities::default()
        }
    }
}

/// Whether `rights` hold the capability `name`.
fn holds(server: &ServerRights, rights: &Rights, name: &str) -> bool {
    server
        .capabilities
        .id(name)
        .is_some_and(|id| rights.capabilities.contains(id))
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

/// What the rescue reads: the blocks of each realm, which chunks will never load, its spawn
/// point, the players' bodies, the rise allowed and the tick. Each optional: a server always has them; without one
/// (a test), the player is marked [`Placing`] and left to `place_players`.
#[derive(SystemParam)]
pub(crate) struct Rescue<'w, 's> {
    lands: Realms<'w, 's, (Option<&'static RealmBlocks>, Option<&'static SpawnPoint>)>,
    blocks: Option<Res<'w, Blocks>>,
    bodies: Option<Res<'w, Bodies>>,
    generation: Option<Res<'w, ChunkGeneration>>,
    limits: Option<Res<'w, JoinLimits>>,
    tick: Option<Res<'w, Tick>>,
}

impl Rescue<'_, '_> {
    fn world(&self, realm: RealmId) -> Option<&RealmBlocks> {
        self.lands.get(realm)?.0
    }

    fn spawn(&self, realm: RealmId) -> Option<SubBlockPos> {
        Some(self.lands.get(realm)?.1?.0)
    }

    /// What is left of `abilities` in a player of `body`.
    fn within(&self, body: Option<&BodyState>, abilities: MoveAbilities) -> MoveAbilities {
        self.bodies
            .as_ref()
            .map_or(abilities, |bodies| abilities.within(bodies.motion(body)))
    }

    /// The players' body for one at `feet` that holds another; `None` when it has it already.
    fn players_own(
        &self,
        realm: RealmId,
        held: Option<&BodyState>,
        feet: SubBlockPos,
    ) -> Option<BodyState> {
        let bodies = self.bodies.as_ref()?;
        let own = bodies.players();
        if held?.body == own.body {
            return None;
        }
        let posture = self
            .world(realm)
            .zip(self.blocks.as_ref())
            .and_then(|(world, blocks)| {
                posture_at(world, &blocks.0, bodies.motion(Some(&own)), feet)
            });
        Some(BodyState {
            posture: posture.unwrap_or(own.posture),
            ..own
        })
    }

    /// Whether a player of `body` at `feet` overlaps a solid or unknown cell (without the world,
    /// assumed inside).
    fn inside(&self, realm: RealmId, body: Option<&BodyState>, feet: SubBlockPos) -> bool {
        match (self.world(realm), &self.blocks, &self.bodies) {
            (Some(world), Some(blocks), Some(bodies)) => {
                overlaps_solid(world, &blocks.0, bodies.of(body).aabb(feet))
            }
            _ => true,
        }
    }

    /// Where a player of `body` at `feet` goes now: placement's rule, never timed out here (an unknown
    /// cell waits, marked [`Placing`]).
    fn settle(&self, realm: RealmId, body: Option<&BodyState>, feet: SubBlockPos) -> Settle {
        let (Some(world), Some(blocks), Some(bodies), Some(generation), Some(limits)) = (
            self.world(realm),
            &self.blocks,
            &self.bodies,
            &self.generation,
            &self.limits,
        ) else {
            return Settle::Wait;
        };
        let missing = |pos| generation.missing(RealmChunk::new(realm, pos));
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
    Option<&'a mut BodyState>,
    Option<&'a Placing>,
    Option<&'a mut PlayerTrail>,
);

/// Recomputes the [`MoveAbilities`] of each player whose link's [`Rights`] or whose [`PlayerMode`] changed since
/// the last run (inserted at spawn, replaced by a command or at a grant's end). Nothing to do on a
/// tick without a change; on one with, one pass over the players (bounded by who is online,
/// never by the world). A value unchanged is not written, so nothing is replicated for it. A
/// player losing noclip inside blocks is rescued at once, and one losing the right to another body
/// has the players' again (see the module).
pub(crate) fn follow_rights(
    changed: Query<'_, '_, (), Or<(Changed<Rights>, Changed<PlayerMode>)>>,
    modes: PlayModes<'_>,
    links: Query<'_, '_, Ref<'_, Rights>>,
    server: Option<Res<'_, ServerRights>>,
    rescue: Rescue<'_, '_>,
    mut players: Query<
        '_,
        '_,
        (
            Entity,
            (&SessionPlayer, &InRealm),
            &ControlledBy,
            &mut MoveAbilities,
            Option<Body<'_>>,
            Option<Ref<'_, PlayerMode>>,
            Option<&mut PlayerGauges>,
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
    for (entity, (session, &InRealm(realm)), owner, mut abilities, body, mode, gauges) in
        &mut players
    {
        let Ok(rights) = links.get(owner.owner) else {
            continue;
        };
        if !rights.is_changed() && !mode.as_ref().is_some_and(DetectChanges::is_changed) {
            continue;
        }
        let rules = modes.rules(mode.as_deref());
        // The rights say nothing of a dead player: it stays so.
        let next = MoveAbilities {
            inert: abilities.inert,
            ..abilities_in(rules, move_abilities(&server, &rights))
        };
        let Some((state, mut pos, mut prev, mut vel, mut held, placing, trail)) = body else {
            abilities.set_if_neq(next);
            continue;
        };
        // `/body` alone gives another body today: whoever may not run it has the players'.
        let own = (!holds(&server, &rights, BODY))
            .then(|| rescue.players_own(realm, held.as_deref(), pos.0))
            .flatten();
        // Written only when it changes: a write is replicated.
        if let Some(own) = own
            && let Some(held) = held.as_deref_mut()
        {
            *held = own;
        }
        let held = held.as_deref();
        let within = rescue.within(held, next);
        if state.flying()
            && !within.fly
            && let Some(mut gauges) = gauges
        {
            gauges.spare_fall();
        }
        let inside = || rescue.inside(realm, held, pos.0);
        let stuck = if own.is_some() {
            // Its box may have grown into blocks, unless it still goes through them.
            !(state.noclipping() && within.noclip && within.fly) && inside()
        } else {
            needs_rescue(state, &within, inside)
        };
        if stuck {
            let player_id = session.player.get();
            // A restored noclipper's mark, if any, is an ordinary one from now on: it never keeps
            // a player in blocks again.
            let ordinary = placing.map(|placing| Placing {
                noclip: false,
                ..*placing
            });
            let (feet, mark) = match rescue.settle(realm, held, pos.0) {
                Settle::Stay => (pos.0, ordinary),
                Settle::MoveTo(feet) => (feet, ordinary),
                // Without the spawn point (a test), left to placement where it is.
                Settle::ToSpawn => (
                    rescue.spawn(realm).unwrap_or(pos.0),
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
                debug!(player_id, "a right revoked inside blocks: moved out");
                pos.0 = feet;
                prev.0 = feet;
                vel.0 = SubBlockPos::new(0, 0, 0);
                if let Some(mut trail) = trail {
                    trail.forget();
                }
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
