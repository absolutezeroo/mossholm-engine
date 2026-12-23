//! `/noclip [on|off]` (capability `mossholm.noclip`, a cheat; ADR 0031, step D5-8b): turns the
//! issuer's own noclip on or off. Noclip is a held mode of the client's input
//! (`MoveInput::NOCLIP`, honoured by the simulation only while flying and with
//! `MoveAbilities::noclip`), so the server holds no noclip state of its own: the reply says
//! which way to turn (`mossholm.noclip.on` or `mossholm.noclip.off`) and the issuer's client sets its
//! toggle from it (a client key is a later decision). Without an argument it turns the other
//! way from the mode the player's latest input holds. A modified client gains nothing from
//! this command: it could set the bit anyway, and the simulation ignores it without the
//! ability. Like every cheat command that succeeds, it marks the world as one where a cheat
//! was used (`CheatMark`), `off` included: running a cheat command is using cheats.

use bevy::prelude::*;
use game_protocol::{MoveInput, ReplyText};
use game_sim::PlayerInput;
use lightyear::prelude::ControlledBy;

use super::{AppCommandExt, CommandCall, CommandResult, ServerRights};
use crate::command::{ArgKind, ArgSpec, ArgValue, CommandSpec};
use crate::roles::{FLY, NOCLIP};
use crate::session::{LinkIdentity, Sessions};

pub(super) fn register(app: &mut App) {
    app.add_command(
        CommandSpec {
            name: "noclip".to_owned(),
            description: "Fly through blocks (on, off, or the other way)".to_owned(),
            capability: NOCLIP.to_owned(),
            args: vec![ArgSpec::optional(
                "mode",
                ArgKind::Choice(vec!["on".to_owned(), "off".to_owned()]),
            )],
        },
        noclip,
    );
}

/// The issuer's own player is its link's ([`Sessions::player_of_link`]).
fn noclip(
    In(call): In<CommandCall>,
    server: Res<'_, ServerRights>,
    sessions: Res<'_, Sessions>,
    links: Query<'_, '_, &LinkIdentity>,
    players: Query<'_, '_, (&PlayerInput, &ControlledBy)>,
) -> CommandResult {
    let no_player = || ReplyText::new("mossholm.noclip.no_player", &[]);
    let link = call.link().ok_or_else(no_player)?;
    let (input, _) = sessions
        .player_of_link(link, links.get(link).ok(), |entity| {
            players.get(entity).ok().map(|(_, owner)| owner.owner)
        })
        .and_then(|entity| players.get(entity).ok())
        .ok_or_else(no_player)?;
    let on = match call.args.first() {
        Some(ArgValue::Choice(0)) => true,
        Some(ArgValue::Choice(_)) => false,
        _ => input.0.modes & MoveInput::NOCLIP == 0,
    };
    // Noclip only while flying: turning it on without the right to fly would do nothing.
    // Turning it off always works (a player whose flight ended can still turn its toggle off).
    let may_fly = server
        .capabilities
        .id(FLY)
        .is_some_and(|id| call.rights.capabilities.contains(id));
    if on && !may_fly {
        return Err(ReplyText::new("mossholm.noclip.needs_fly", &[]));
    }
    Ok(ReplyText::new(
        if on {
            "mossholm.noclip.on"
        } else {
            "mossholm.noclip.off"
        },
        &[],
    ))
}

#[cfg(test)]
mod tests;
