//! `/apart [slot]` (capability `mossholm.basic`): why the stack in the issuer's own hand and another it carries do not
//! become one: two items, stacks inside, wear, what they carry, or one that is full. Without a slot, the first stack of
//! the same item that stays apart. Slots are counted from 1, as the keys of the bar are.
//!
//! It is the rule by which stacks are joined (`HeldStack::apart_from`), not another one beside it. That the two do not
//! carry the same is all that is said of their data, to the player as in the log: whose it is and what it says stays
//! with the mods that keep it. It changes nothing and tells only of the issuer's own stacks, so that everyone may ask.

use bevy::prelude::*;
use game_protocol::{FIRST_WORN_SLOT, ReplyText};
use game_sim::Items;
use lightyear::prelude::ControlledBy;

use super::{AppCommandExt, BASIC, CommandCall, CommandResult};
use crate::command::{ArgKind, ArgSpec, ArgValue, CommandSpec};
use crate::inventory::{Apart, HeldStack, Inventory, SelectedSlot};
use crate::session::{LinkIdentity, Sessions};

pub(super) fn register(app: &mut App) {
    let slots = ArgKind::Integer {
        min: 1,
        max: i64::from(FIRST_WORN_SLOT),
    };
    app.add_command(
        CommandSpec {
            name: "apart".to_owned(),
            description: "Say why what you hold and another stack do not become one".to_owned(),
            capability: BASIC.to_owned(),
            args: vec![ArgSpec::optional("slot", slots)],
        },
        apart,
    );
}

/// The issuer's own player is its link's ([`Sessions::player_of_link`]).
fn apart(
    In(call): In<CommandCall>,
    sessions: Res<'_, Sessions>,
    links: Query<'_, '_, &LinkIdentity>,
    players: Query<'_, '_, (&ControlledBy, &Inventory, Option<&SelectedSlot>)>,
    items: Option<Res<'_, Items>>,
) -> CommandResult {
    let no_player = || ReplyText::new("mossholm.apart.no_player", &[]);
    let link = call.link().ok_or_else(no_player)?;
    let player = sessions.player_of_link(link, links.get(link).ok(), |entity| {
        players.get(entity).ok().map(|(owner, ..)| owner.owner)
    });
    let player = player.and_then(|player| players.get(player).ok());
    let (_, inventory, selected) = player.ok_or_else(no_player)?;
    let hand = selected.copied().unwrap_or_default().0;
    let held =
        (inventory.get(hand)).ok_or_else(|| ReplyText::new("mossholm.apart.nothing", &[]))?;
    let most = (items.as_deref())
        .and_then(|items| items.get(items.id_of(&held.name)?))
        .map_or(1, |kind| kind.max_stack);
    let said = |key: &str, slot: u16| ReplyText::new(key, &[&(u32::from(slot) + 1).to_string()]);

    if let Some(&ArgValue::Integer(asked)) = call.args.first() {
        // Within the argument's range: from 1.
        let slot = u16::try_from(asked.saturating_sub(1)).unwrap_or(u16::MAX);
        if slot == hand {
            return Err(said("mossholm.apart.same", slot));
        }
        let other = (inventory.get(slot)).ok_or_else(|| said("mossholm.apart.empty", slot))?;
        return Ok(said(why(held, other, most), slot));
    }
    let alike: Vec<(u16, &str)> = (inventory.iter())
        .filter(|(slot, other)| *slot != hand && other.name == held.name)
        .map(|(slot, other)| (slot, why(held, other, most)))
        .collect();
    let &(slot, key) = (alike.iter().find(|(_, key)| *key != NOTHING))
        .or_else(|| alike.first())
        .ok_or_else(|| ReplyText::new("mossholm.apart.alone", &[]))?;
    Ok(said(key, slot))
}

const NOTHING: &str = "mossholm.apart.nothing_does";

/// What keeps `held` and `other` apart, as a key of the language files; a stack holds at most `most`.
fn why(held: &HeldStack, other: &HeldStack, most: u16) -> &'static str {
    match held.apart_from(other) {
        Some(Apart::Item) => "mossholm.apart.item",
        Some(Apart::Inside) => "mossholm.apart.inside",
        Some(Apart::Wear) => "mossholm.apart.wear",
        Some(Apart::Data) => "mossholm.apart.data",
        None if held.quantity.get().max(other.quantity.get()) >= most => "mossholm.apart.full",
        None => NOTHING,
    }
}

#[cfg(test)]
mod tests;
