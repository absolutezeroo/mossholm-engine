//! `/held [take] [player]` (capability `mossholm.basic`; ADR 0109): what the issuer's player left in realms that ended and that waits for
//! it, or takes it, as far as there is room. With a player (capability `mossholm.held`), one online who must rank strictly below: what
//! waits for that one, or gives it.
//!
//! It is the engine's, and no pack's: whatever becomes of the pack that made a realm, nobody is kept from their own things.

use std::collections::BTreeMap;

use bevy::prelude::*;
use game_protocol::ReplyText;

use super::about::{AboutPlayer, player_arg};
use super::{AppCommandExt, BASIC, CommandCall, CommandResult, joined};
use crate::command::{ArgKind, ArgSpec, ArgValue, CommandSpec};
use crate::gauges::Dead;
use crate::inventory::ItemSystem;
use crate::joining::{KeptMode, OwnSlots};
use crate::rights::ServerRights;
use crate::roles::HELD;
use crate::waiting::Waiting;

const TAKE: &str = "take";

pub(super) fn register(app: &mut App) {
    app.add_command(
        CommandSpec {
            name: "held".to_owned(),
            description: "Say what waits for you from realms that ended, or take it".to_owned(),
            capability: BASIC.to_owned(),
            args: vec![ArgSpec::optional("take", ArgKind::Word), player_arg()],
        },
        held,
    );
}

fn held(
    In(call): In<CommandCall>,
    about: AboutPlayer<'_, '_>,
    server: Res<'_, ServerRights>,
    mut players: Query<'_, '_, (&mut Waiting, &KeptMode, Has<Dead>)>,
    own: OwnSlots<'_>,
    mut items: ItemSystem<'_, '_>,
) -> CommandResult {
    let takes = match call.args.first() {
        None => false,
        Some(ArgValue::Word(word)) if word == TAKE => true,
        Some(_) => return Err(ReplyText::new("mossholm.held.usage", &[])),
    };
    let named = call.args.get(1);
    let of_others = server.capabilities.id(HELD);
    if named.is_some() && !of_others.is_some_and(|id| call.rights.capabilities.contains(id)) {
        return Err(ReplyText::new("mossholm.held.not_others", &[]));
    }
    let (entity, _) = about.of(&call, named, "mossholm.held.no_player")?;
    let (mut waits, kept, dead) =
        (players.get_mut(entity)).map_err(|_| ReplyText::new("mossholm.held.no_player", &[]))?;
    let none = || ReplyText::new("mossholm.held.none", &[]);
    if !takes {
        let mut all: BTreeMap<(&str, &str), u32> = BTreeMap::new();
        for (_, stack, about) in waits.iter() {
            let of = all.entry((&*about.realm, stack.name.as_str())).or_default();
            *of = of.saturating_add(u32::from(stack.quantity.get()));
        }
        let things = (all.iter()).map(|((realm, item), count)| format!("{count} {item} ({realm})"));
        return Ok(if all.is_empty() {
            none()
        } else {
            ReplyText::new("mossholm.held.waits", &[&joined(things)])
        });
    }
    if dead {
        return Err(ReplyText::new("mossholm.held.dead", &[]));
    }
    // What is put in the slots that a realm lends stays there.
    if !own.has(kept) {
        return Err(ReplyText::new("mossholm.held.not_here", &[]));
    }
    let slots: Vec<u16> = waits.iter().map(|(slot, ..)| slot).collect();
    if slots.is_empty() {
        return Ok(none());
    }
    let mut taken = 0_u32;
    for slot in slots {
        match waits.take((entity, slot), &mut items) {
            Ok(count) => taken = taken.saturating_add(u32::from(count)),
            // Another may fit still.
            Err(why) => debug!(slot, why, "a stack that waits is not taken"),
        }
    }
    let left = waits.iter().count().to_string();
    Ok(match (taken, &*left) {
        (0, _) => ReplyText::new("mossholm.held.no_room", &[&left]),
        (_, "0") => ReplyText::new("mossholm.held.taken", &[&taken.to_string()]),
        _ => ReplyText::new("mossholm.held.taken_some", &[&taken.to_string(), &left]),
    })
}
