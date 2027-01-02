//! Whose player a command acts on: the one of the link that typed it, and no other.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_persistence::RealmId;
use lightyear::prelude::ControlledBy;

use super::CommandCall;
use crate::realm::InRealm;
use crate::session::{LinkIdentity, Sessions};

/// Finds the issuer's own player. Every command that acts on whoever typed it asks here, and says in its own words that
/// there is none.
#[derive(SystemParam)]
pub(crate) struct OwnPlayer<'w, 's> {
    sessions: Res<'w, Sessions>,
    links: Query<'w, 's, &'static LinkIdentity>,
    owners: Query<'w, 's, &'static ControlledBy>,
    realms: Query<'w, 's, &'static InRealm>,
}

impl OwnPlayer<'_, '_> {
    /// The player entity that the link of `call` controls ([`Sessions::player_of_link`]): none for the console, for a link
    /// without a player, nor for a second link of an identity that is online, which was given none (INV-28).
    pub(crate) fn of(&self, call: &CommandCall) -> Option<Entity> {
        let link = call.link()?;
        let identity = self.links.get(link).ok();
        (self.sessions).player_of_link(link, identity, |entity| {
            self.owners.get(entity).ok().map(|owner| owner.owner)
        })
    }

    /// The realm of that player; the main one for whoever has none.
    pub(crate) fn realm(&self, call: &CommandCall) -> RealmId {
        let player = self.of(call);
        let realm = player.and_then(|player| self.realms.get(player).ok());
        realm.copied().unwrap_or_default().0
    }
}

#[cfg(test)]
mod tests;
