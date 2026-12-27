//! `/give <item> [count]` (capability `mossholm.give`, a cheat): puts items in the
//! issuer's own inventory, through the item system. The item is named by its full name, or by
//! the part after the namespace when one item alone has it. Like every cheat command that
//! succeeds, it marks the world as one where a cheat was used (`CheatMark`).

use bevy::prelude::*;
use game_content::items::{ItemRegistry, ItemType};
use game_protocol::ReplyText;
use game_sim::Items;
use game_voxel::ItemTypeId;
use lightyear::prelude::ControlledBy;

use super::{AppCommandExt, CommandCall, CommandResult};
use crate::command::{ArgKind, ArgSpec, ArgValue, CommandSpec};
use crate::inventory::{ItemSystem, Refused};
use crate::roles::GIVE;
use crate::session::{LinkIdentity, Sessions};

/// The most one command asks for: more than any inventory holds.
const MAX_GIVEN: i64 = 1_000_000;

pub(super) fn register(app: &mut App) {
    app.add_command(
        CommandSpec {
            name: "give".to_owned(),
            description: "Give yourself items".to_owned(),
            capability: GIVE.to_owned(),
            args: vec![
                ArgSpec::required("item", ArgKind::Word),
                ArgSpec::optional(
                    "count",
                    ArgKind::Integer {
                        min: 1,
                        max: MAX_GIVEN,
                    },
                ),
            ],
        },
        give,
    );
}

/// The issuer's own player is its link's ([`Sessions::player_of_link`]).
fn give(
    In(call): In<CommandCall>,
    sessions: Res<'_, Sessions>,
    links: Query<'_, '_, &LinkIdentity>,
    players: Query<'_, '_, &ControlledBy>,
    items: Option<Res<'_, Items>>,
    mut system: ItemSystem<'_, '_>,
) -> CommandResult {
    let Some(ArgValue::Word(name)) = call.args.first() else {
        return Err(ReplyText::new("mossholm.give.unknown", &[""]));
    };
    let (kind, item) = items
        .as_deref()
        .and_then(|items| item_named(items, name))
        .ok_or_else(|| ReplyText::new("mossholm.give.unknown", &[name]))?;
    let count = match call.args.get(1) {
        Some(&ArgValue::Integer(count)) => u32::try_from(count).unwrap_or(1),
        _ => 1,
    };
    let no_player = || ReplyText::new("mossholm.give.no_player", &[]);
    let link = call.link().ok_or_else(no_player)?;
    let player = sessions
        .player_of_link(link, links.get(link).ok(), |entity| {
            players.get(entity).ok().map(|owner| owner.owner)
        })
        .ok_or_else(no_player)?;
    let full_name = item.name.clone();
    match system.give_now(player, kind, count) {
        Ok(given) => Ok(ReplyText::new(
            "mossholm.give.done",
            &[&full_name, &given.to_string()],
        )),
        Err(Refused::Full) => Err(ReplyText::new("mossholm.give.full", &[])),
        Err(Refused::NoIds) => Err(ReplyText::new("mossholm.give.no_ids", &[])),
        Err(Refused::NotSaving) => Err(ReplyText::new("mossholm.give.not_saving", &[])),
        Err(Refused::NoInventory) => Err(no_player()),
    }
}

/// The item type `name` names.
fn item_named<'a>(items: &'a ItemRegistry, name: &str) -> Option<(ItemTypeId, &'a ItemType)> {
    if let Some(id) = items.id_of(name) {
        return items.get(id).map(|item| (id, item));
    }
    let mut found = items.iter().filter(|(_, item)| {
        item.name
            .split_once(':')
            .is_some_and(|(_, path)| path == name)
    });
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

#[cfg(test)]
mod tests;
