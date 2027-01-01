//! Whose player a command acts on: the one of the link that typed it, and no other.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use lightyear::prelude::ControlledBy;

use super::CommandCall;
use crate::session::{LinkIdentity, Sessions};

/// Finds the issuer's own player. Every command that acts on whoever typed it asks here, and says in its own words that
/// there is none.
#[derive(SystemParam)]
pub(crate) struct OwnPlayer<'w, 's> {
    sessions: Res<'w, Sessions>,
    links: Query<'w, 's, &'static LinkIdentity>,
    owners: Query<'w, 's, &'static ControlledBy>,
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
}

#[cfg(test)]
mod tests;
