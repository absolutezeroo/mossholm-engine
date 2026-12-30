//! `/mode [name] [player]` (capability `mossholm.mode`, a cheat; ADR 0099): the mode the issuer's player is in
//! and those there are, or another one for it, or for the online player of that number, who must rank strictly
//! below. A mode is named by its full name, or by the part after the pack when one mode alone has it. What a
//! change does is [`ModeChanger`]'s.

use bevy::prelude::*;
use game_protocol::{PlayerId, ReplyText};
use lightyear::prelude::ControlledBy;

use super::{AppCommandExt, CommandCall, CommandResult, Rights};
use crate::command::{ArgKind, ArgSpec, ArgValue, CommandSpec};
use crate::mode_switch::{ModeChanger, NotChanged};
use crate::roles::MODE;
use crate::roles::rules::{Actor, Target, may_act_on};
use crate::session::{LinkIdentity, SessionPlayer, Sessions};

pub(super) fn register(app: &mut App) {
    app.add_command(
        CommandSpec {
            name: "mode".to_owned(),
            description: "Say or change your mode, or that of a player below you".to_owned(),
            capability: MODE.to_owned(),
            args: vec![
                ArgSpec::optional("name", ArgKind::Word),
                ArgSpec::optional(
                    "player",
                    ArgKind::Integer {
                        min: 1,
                        max: i64::from(u32::MAX),
                    },
                ),
            ],
        },
        mode,
    );
}

fn mode(
    In(call): In<CommandCall>,
    sessions: Res<'_, Sessions>,
    links: Query<'_, '_, (&LinkIdentity, Option<&Rights>)>,
    players: Query<'_, '_, (&SessionPlayer, &ControlledBy)>,
    mut changer: ModeChanger<'_, '_>,
) -> CommandResult {
    let own = call.link().and_then(|link| {
        let identity = links.get(link).ok().map(|(identity, _)| identity);
        sessions.player_of_link(link, identity, |entity| {
            players.get(entity).ok().map(|(_, owner)| owner.owner)
        })
    });
    let no_player = || ReplyText::new("mossholm.mode.no_player", &[]);
    let Some(ArgValue::Word(name)) = call.args.first() else {
        let now = changer.now(own.ok_or_else(no_player)?);
        let modes = changer.modes();
        let names: Vec<&str> = (modes.iter())
            .flat_map(|modes| modes.iter().map(|(name, _)| name))
            .collect();
        let now = now
            .and_then(|now| Some(modes?.get(now)?.0))
            .ok_or_else(|| ReplyText::new("mossholm.mode.none", &[]))?;
        return Ok(ReplyText::new(
            "mossholm.mode.is",
            &[now, &names.join(", ")],
        ));
    };
    let unknown = || ReplyText::new("mossholm.mode.unknown", &[name]);
    let (to, full) = changer
        .modes()
        .and_then(|modes| {
            let to = modes.named(name)?;
            Some((to, modes.get(to)?.0.to_owned()))
        })
        .ok_or_else(unknown)?;
    // Its own number is itself: nothing is asked of ranks then.
    let (entity, other) = match call.args.get(1) {
        Some(&ArgValue::Integer(raw)) => {
            let number = raw.to_string();
            let offline = || ReplyText::new("mossholm.target.offline", &[&number]);
            let entity = (u32::try_from(raw).ok().and_then(PlayerId::new))
                .and_then(|player| sessions.player_entity(player))
                .ok_or_else(offline)?;
            if own == Some(entity) {
                (entity, None)
            } else {
                let (whose, owner) = players.get(entity).map_err(|_| offline())?;
                let rights = (links.get(owner.owner).ok())
                    .and_then(|(_, rights)| rights)
                    .ok_or_else(offline)?;
                let target = Target {
                    player: whose.player,
                    rank: rights.rank,
                };
                let issuer = own.and_then(|own| players.get(own).ok());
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
                (entity, Some(number))
            }
        }
        _ => (own.ok_or_else(no_player)?, None),
    };
    match changer.change(entity, to) {
        Ok(_) => Ok(match other {
            Some(number) => ReplyText::new("mossholm.mode.set_other", &[&number, &full]),
            None => ReplyText::new("mossholm.mode.set", &[&full]),
        }),
        Err(NotChanged::NoPlayer) => Err(no_player()),
        Err(NotChanged::NoMode) => Err(unknown()),
        Err(NotChanged::NotSaving) => Err(ReplyText::new("mossholm.mode.not_saving", &[])),
        Err(NotChanged::TooManySets) => Err(ReplyText::new("mossholm.mode.too_many_sets", &[])),
    }
}

#[cfg(test)]
mod tests;
