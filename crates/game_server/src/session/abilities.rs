//! Movement abilities from rights (ADR 0026 and ADR 0031, step D5-5d): a player flies iff its
//! link's effective capabilities ([`Rights`]) hold `core.fly` (a cheat: held by nobody, the
//! owner included, where the world forbids cheats), up to its rights' fly speed quota. Set at
//! spawn (`join.rs`, which also restores a player saved flying only if it may still fly), then
//! kept in step by [`follow_rights`] whenever the link's rights change (a command, a grant
//! that ended): a change applies at once, never at the next login. `MoveAbilities` is
//! replicated and predicted, so the client follows without code of its own; a player that
//! loses `core.fly` while flying simply stops flying (`game_sim` honours the fly bit only with
//! the ability).

use bevy::prelude::*;
use game_sim::MoveAbilities;
use lightyear::prelude::ControlledBy;

use super::SessionPlayer;
use crate::commands::{Rights, ServerRights};
use crate::roles::FLY;

/// The movement abilities `rights` give: flight at the rights' quota with `core.fly`, else
/// the default abilities (no flight, the base level: the quota of a player who may not fly is
/// never sent).
pub fn move_abilities(server: &ServerRights, rights: &Rights) -> MoveAbilities {
    let fly = server
        .capabilities
        .id(FLY)
        .is_some_and(|id| rights.capabilities.contains(id));
    if fly {
        MoveAbilities {
            fly: true,
            max_fly_speed: rights.max_fly_speed,
            noclip: false,
        }
    } else {
        MoveAbilities::default()
    }
}

/// Recomputes the [`MoveAbilities`] of each player whose link's [`Rights`] changed since the
/// last run (inserted at spawn, replaced by a command or at a grant's end). Nothing to do on a
/// tick without a change; on one with, one pass over the players (bounded by who is online,
/// never by the world). A value unchanged is not written, so nothing is replicated for it.
pub(crate) fn follow_rights(
    changed: Query<'_, '_, (), Changed<Rights>>,
    links: Query<'_, '_, Ref<'_, Rights>>,
    server: Option<Res<'_, ServerRights>>,
    mut players: Query<'_, '_, (&ControlledBy, &mut MoveAbilities), With<SessionPlayer>>,
) {
    if changed.is_empty() {
        return;
    }
    // Rights without the server's: never (they are computed from it).
    let Some(server) = server else {
        return;
    };
    for (owner, mut abilities) in &mut players {
        if let Ok(rights) = links.get(owner.owner)
            && rights.is_changed()
        {
            abilities.set_if_neq(move_abilities(&server, &rights));
        }
    }
}

#[cfg(test)]
mod tests;
