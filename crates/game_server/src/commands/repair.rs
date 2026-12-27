//! `/repair [percent]` (capability `mossholm.repair`, a cheat): gives its uses back to the item in the
//! issuer's own hand, through the item system: all of them, or that many in a hundred. The stack stays the
//! same one, with all that mods keep on it.

use bevy::prelude::*;
use game_protocol::ReplyText;
use lightyear::prelude::ControlledBy;

use super::{AppCommandExt, CommandCall, CommandResult};
use crate::command::{ArgKind, ArgSpec, ArgValue, CommandSpec};
use crate::inventory::{ItemSystem, NotMended, SelectedSlot};
use crate::roles::REPAIR;
use crate::session::{LinkIdentity, Sessions};

pub(super) fn register(app: &mut App) {
    app.add_command(
        CommandSpec {
            name: "repair".to_owned(),
            description: "Mend the item in your hand".to_owned(),
            capability: REPAIR.to_owned(),
            args: vec![ArgSpec::optional(
                "percent",
                ArgKind::Integer { min: 1, max: 100 },
            )],
        },
        repair,
    );
}

/// The issuer's own player is its link's ([`Sessions::player_of_link`]).
fn repair(
    In(call): In<CommandCall>,
    sessions: Res<'_, Sessions>,
    links: Query<'_, '_, &LinkIdentity>,
    players: Query<'_, '_, (&ControlledBy, Option<&SelectedSlot>)>,
    mut system: ItemSystem<'_, '_>,
) -> CommandResult {
    let percent = match call.args.first() {
        Some(&ArgValue::Integer(percent)) => u16::try_from(percent).unwrap_or(100).min(100),
        _ => 100,
    };
    let no_player = || ReplyText::new("mossholm.repair.no_player", &[]);
    let link = call.link().ok_or_else(no_player)?;
    let player = sessions
        .player_of_link(link, links.get(link).ok(), |entity| {
            players.get(entity).ok().map(|(owner, _)| owner.owner)
        })
        .ok_or_else(no_player)?;
    let slot = players.get(player).ok().and_then(|(_, selected)| selected);
    let slot = slot.copied().unwrap_or_default().0;
    match system.mend_now(player, slot, percent) {
        Ok((name, uses)) => Ok(ReplyText::new(
            "mossholm.repair.done",
            &[&name, &uses.to_string()],
        )),
        Err(NotMended::Nothing) => Err(ReplyText::new("mossholm.repair.nothing", &[])),
        Err(NotMended::NeverWears) => Err(ReplyText::new("mossholm.repair.never_wears", &[])),
        Err(NotMended::Whole) => Err(ReplyText::new("mossholm.repair.whole", &[])),
        Err(NotMended::NotSaving) => Err(ReplyText::new("mossholm.repair.not_saving", &[])),
        Err(NotMended::NoInventory) => Err(no_player()),
    }
}

#[cfg(test)]
mod tests;
