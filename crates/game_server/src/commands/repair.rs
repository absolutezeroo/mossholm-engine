//! `/repair [percent]` (capability `mossholm.repair`, a cheat): gives its uses back to the item in the
//! issuer's own hand, through the item system: all of them, or that many in a hundred. The stack stays the
//! same one, with all that mods keep on it.

use bevy::prelude::*;
use game_protocol::ReplyText;

use super::{AppCommandExt, CommandCall, CommandResult, OwnPlayer};
use crate::command::{ArgKind, ArgSpec, ArgValue, CommandSpec};
use crate::inventory::{ItemSystem, NotMended, SelectedSlot};
use crate::roles::REPAIR;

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

fn repair(
    In(call): In<CommandCall>,
    own: OwnPlayer<'_, '_>,
    selected: Query<'_, '_, &SelectedSlot>,
    mut system: ItemSystem<'_, '_>,
) -> CommandResult {
    let percent = match call.args.first() {
        Some(&ArgValue::Integer(percent)) => u16::try_from(percent).unwrap_or(100).min(100),
        _ => 100,
    };
    let no_player = || ReplyText::new("mossholm.repair.no_player", &[]);
    let player = own.of(&call).ok_or_else(no_player)?;
    let slot = selected.get(player).copied().unwrap_or_default().0;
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
