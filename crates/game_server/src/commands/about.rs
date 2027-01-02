//! Which player a command is about, when it takes one: whoever typed it, or the online player of a number, who must rank
//! strictly below.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_protocol::{PlayerId, ReplyText};
use lightyear::prelude::ControlledBy;

use super::{CommandCall, OwnPlayer, Rights};
use crate::command::{ArgKind, ArgSpec, ArgValue};
use crate::roles::rules::{Actor, Target, may_act_on};
use crate::session::{SessionPlayer, Sessions};

/// The argument of the command that names another player, by number.
pub(super) fn player_arg() -> ArgSpec {
    let number = ArgKind::Integer {
        min: 1,
        max: i64::from(u32::MAX),
    };
    ArgSpec::optional("player", number)
}

/// Finds the player a command is about.
#[derive(SystemParam)]
pub(super) struct AboutPlayer<'w, 's> {
    own: OwnPlayer<'w, 's>,
    sessions: Res<'w, Sessions>,
    links: Query<'w, 's, &'static Rights>,
    players: Query<'w, 's, (&'static SessionPlayer, &'static ControlledBy)>,
}

impl AboutPlayer<'_, '_> {
    /// The player of whoever typed the command.
    pub(super) fn own(&self, call: &CommandCall) -> Option<Entity> {
        self.own.of(call)
    }

    /// The player that `named`, the argument of [`player_arg`], names, and its number, or whoever typed the command; `none`
    /// is said to who has no player.
    pub(super) fn of(
        &self,
        call: &CommandCall,
        named: Option<&ArgValue>,
        none: &'static str,
    ) -> Result<(Entity, Option<String>), ReplyText> {
        let own = self.own.of(call);
        let no_player = || ReplyText::new(none, &[]);
        let Some(&ArgValue::Integer(raw)) = named else {
            return Ok((own.ok_or_else(no_player)?, None));
        };
        let number = raw.to_string();
        let offline = || ReplyText::new("mossholm.target.offline", &[&number]);
        let entity = (u32::try_from(raw).ok().and_then(PlayerId::new))
            .and_then(|player| self.sessions.player_entity(player))
            .ok_or_else(offline)?;
        // Its own number is itself: nothing is asked of ranks then.
        if own == Some(entity) {
            return Ok((entity, None));
        }
        let (whose, owner) = self.players.get(entity).map_err(|_| offline())?;
        let rights = self.links.get(owner.owner).map_err(|_| offline())?;
        let target = Target {
            player: whose.player,
            rank: rights.rank,
        };
        let issuer = own.and_then(|own| self.players.get(own).ok());
        let actor = match (call.link(), issuer) {
            (None, _) => Actor::Console,
            (Some(_), Some((issuer, _))) => Actor::Player {
                player: issuer.player,
                rank: call.rights.rank,
                capabilities: &call.rights.capabilities,
            },
            (Some(_), None) => return Err(no_player()),
        };
        may_act_on(&actor, target).map_err(super::permissions::refusal)?;
        Ok((entity, Some(number)))
    }
}
