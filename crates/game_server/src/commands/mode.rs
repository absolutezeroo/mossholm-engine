//! `/mode [name] [player]` (capability `mossholm.mode`, a cheat; ADR 0099): the mode the issuer's player is in
//! and those there are, or another one for it, or for the online player of that number, who must rank strictly
//! below. A mode is named by its full name, or by the part after the pack when one mode alone has it. What a
//! change does is [`ModeChanger`]'s.

use bevy::prelude::*;
use game_protocol::ReplyText;

use super::about::{AboutPlayer, player_arg};
use super::{AppCommandExt, CommandCall, CommandResult};
use crate::command::{ArgKind, ArgSpec, ArgValue, CommandSpec};
use crate::mode_switch::{ModeChanger, NotChanged};
use crate::roles::MODE;

/// To who has no player to change.
const NO_PLAYER: &str = "mossholm.mode.no_player";

pub(super) fn register(app: &mut App) {
    app.add_command(
        CommandSpec {
            name: "mode".to_owned(),
            description: "Say or change your mode, or that of a player below you".to_owned(),
            capability: MODE.to_owned(),
            args: vec![ArgSpec::optional("name", ArgKind::Word), player_arg()],
        },
        mode,
    );
}

fn mode(
    In(call): In<CommandCall>,
    about: AboutPlayer<'_, '_>,
    mut changer: ModeChanger<'_, '_>,
) -> CommandResult {
    let no_player = || ReplyText::new(NO_PLAYER, &[]);
    let Some(ArgValue::Word(name)) = call.args.first() else {
        let now = changer.now(about.own(&call).ok_or_else(no_player)?);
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
    let (entity, other) = about.of(&call, call.args.get(1), NO_PLAYER)?;
    match changer.change(entity, to) {
        Ok(_) => Ok(match other {
            Some(number) => ReplyText::new("mossholm.mode.set_other", &[&number, &full]),
            None => ReplyText::new("mossholm.mode.set", &[&full]),
        }),
        Err(NotChanged::NoPlayer) => Err(no_player()),
        Err(NotChanged::NoMode) => Err(unknown()),
        Err(NotChanged::NotSaving) => Err(ReplyText::new("mossholm.mode.not_saving", &[])),
        Err(NotChanged::TooManySets) => Err(ReplyText::new("mossholm.mode.too_many_sets", &[])),
        Err(NotChanged::OfRealm) => Err(ReplyText::new("mossholm.mode.of_realm", &[])),
    }
}

#[cfg(test)]
mod tests;
