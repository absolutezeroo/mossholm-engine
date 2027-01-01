//! `/improve <name> [level]` (capability `mossholm.improve`, a cheat): puts an improvement (ADR 0107) on the item in the
//! issuer's own hand, through the item system: one level more than it has, or the level asked, 0 taking it away. The stack
//! stays the same one, and what its packs refuse (another item, one that excludes it) is refused here too.

use bevy::prelude::*;
use game_content::improvements::{MAX_LEVELS, NotImproved};
use game_protocol::ReplyText;
use lightyear::prelude::ControlledBy;

use super::{AppCommandExt, CommandCall, CommandResult};
use crate::command::{ArgKind, ArgSpec, ArgValue, CommandSpec};
use crate::inventory::{ItemSystem, NotBettered, SelectedSlot};
use crate::roles::IMPROVE;
use crate::session::{LinkIdentity, Sessions};

pub(super) fn register(app: &mut App) {
    app.add_command(
        CommandSpec {
            name: "improve".to_owned(),
            description: "Improve the item in your hand".to_owned(),
            capability: IMPROVE.to_owned(),
            args: vec![
                ArgSpec::required("name", ArgKind::Word),
                ArgSpec::optional(
                    "level",
                    ArgKind::Integer {
                        min: 0,
                        max: i64::from(MAX_LEVELS),
                    },
                ),
            ],
        },
        improve,
    );
}

/// The issuer's own player is its link's ([`Sessions::player_of_link`]).
fn improve(
    In(call): In<CommandCall>,
    sessions: Res<'_, Sessions>,
    links: Query<'_, '_, &LinkIdentity>,
    players: Query<'_, '_, (&ControlledBy, Option<&SelectedSlot>)>,
    mut system: ItemSystem<'_, '_>,
) -> CommandResult {
    let no_player = || ReplyText::new("mossholm.improve.no_player", &[]);
    let Some(ArgValue::Word(name)) = call.args.first() else {
        return Err(ReplyText::new("mossholm.improve.unknown", &[]));
    };
    let level = match call.args.get(1) {
        Some(&ArgValue::Integer(level)) => u8::try_from(level).ok(),
        _ => None,
    };
    let link = call.link().ok_or_else(no_player)?;
    let player = sessions
        .player_of_link(link, links.get(link).ok(), |entity| {
            players.get(entity).ok().map(|(owner, _)| owner.owner)
        })
        .ok_or_else(no_player)?;
    let slot = players.get(player).ok().and_then(|(_, selected)| selected);
    let slot = slot.copied().unwrap_or_default().0;
    let refused = |key: &str| Err(ReplyText::new(key, &[]));
    match system.improve_now(player, slot, (name, level)) {
        Ok(0) => Ok(ReplyText::new("mossholm.improve.gone", &[name])),
        Ok(level) => Ok(ReplyText::new(
            "mossholm.improve.done",
            &[name, &level.to_string()],
        )),
        Err(NotBettered::NoInventory) => Err(no_player()),
        Err(NotBettered::NotSaving) => refused("mossholm.improve.not_saving"),
        Err(NotBettered::Nothing) => refused("mossholm.improve.nothing"),
        Err(NotBettered::TooLarge) => refused("mossholm.improve.too_large"),
        Err(NotBettered::HasNot) => refused("mossholm.improve.has_not"),
        Err(NotBettered::Not(why)) => refused(match why {
            NotImproved::Unknown => "mossholm.improve.unknown",
            NotImproved::NotForIt => "mossholm.improve.not_for_it",
            NotImproved::NoSuchLevel => "mossholm.improve.no_such_level",
            NotImproved::Excluded => "mossholm.improve.excluded",
            NotImproved::AlreadyThere => "mossholm.improve.already",
            NotImproved::TooMany => "mossholm.improve.too_many",
        }),
    }
}

#[cfg(test)]
mod tests;
