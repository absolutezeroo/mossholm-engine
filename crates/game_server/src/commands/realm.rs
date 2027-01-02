//! `/realm <name> [player]` (capability `mossholm.realm`, a cheat; ADR 0109): the issuer's player, or the online player of that number,
//! who must rank strictly below, goes to a realm of the packs, to the main one (`main`), or back where it was before (`back`). It is named by its full name, or by
//! the part after the pack when one realm alone has it. It opens if it is not open: `crate::passage` does the rest.

use bevy::prelude::*;
use game_content::realms::MAIN_REALM;
use game_persistence::RealmId;
use game_protocol::ReplyText;
use game_sim::Tick;

use super::about::{AboutPlayer, player_arg};
use super::{AppCommandExt, CommandCall, CommandResult, joined};
use crate::command::{ArgKind, ArgSpec, ArgValue, CommandSpec};
use crate::gauges::Dead;
use crate::passage::{BACK, Destination, Going, goes};
use crate::realm::InRealm;
use crate::realms::{MadeFor, RealmName, WorldRealms};
use crate::roles::REALM;

pub(super) fn register(app: &mut App) {
    app.add_command(
        CommandSpec {
            name: "realm".to_owned(),
            description: "Go to a realm, or send a player below you there".to_owned(),
            capability: REALM.to_owned(),
            args: vec![ArgSpec::required("name", ArgKind::Word), player_arg()],
        },
        realm,
    );
}

fn realm(
    In(call): In<CommandCall>,
    about: AboutPlayer<'_, '_>,
    players: Query<'_, '_, (&InRealm, Has<Dead>, Option<&Going>)>,
    named: Option<Res<'_, WorldRealms>>,
    tick: Res<'_, Tick>,
    mut commands: Commands<'_, '_>,
) -> CommandResult {
    let Some(ArgValue::Word(word)) = call.args.first() else {
        return Err(ReplyText::new("mossholm.realms.none", &[]));
    };
    let (entity, other) = about.of(&call, call.args.get(1), "mossholm.realm.no_player")?;
    let (name, to) = if word == MAIN_REALM {
        (MAIN_REALM, Destination::Main)
    } else if word == BACK {
        (BACK, Destination::Back)
    } else {
        let packs = named.as_deref().map(WorldRealms::packs);
        let packs = packs.filter(|packs| !packs.is_empty());
        let packs = packs.ok_or_else(|| ReplyText::new("mossholm.realms.none", &[]))?;
        let name = packs.named(word).ok_or_else(|| {
            let all = joined(packs.iter().map(|(name, _)| name));
            ReplyText::new("mossholm.realms.unknown", &[word, &all])
        })?;
        let only = RealmName::only(name);
        (
            name,
            Destination::Realm {
                name: only,
                makes: MadeFor::Nobody,
            },
        )
    };
    let (&InRealm(now), dead, going) =
        players
            .get(entity)
            .unwrap_or((&InRealm(RealmId::MAIN), false, None));
    if dead {
        return Err(ReplyText::new("mossholm.realm.dead", &[]));
    }
    let there = match (&to, &named) {
        // No way back begins in the main realm: one only goes on from there.
        (Destination::Main | Destination::Back, _) => now.is_main(),
        (Destination::Realm { name: to, .. }, Some(named)) => {
            named.open().any(|(at, of)| at == now && of == to)
        }
        // No word names a place.
        (Destination::Realm { .. }, None) | (Destination::Place { .. }, _) => false,
    };
    if there {
        return Err(ReplyText::new("mossholm.realm.there", &[]));
    }
    goes(&mut commands, (entity, going), to, *tick);
    Ok(match other {
        Some(number) => ReplyText::new("mossholm.realm.going_other", &[&number, name]),
        None => ReplyText::new("mossholm.realm.going", &[name]),
    })
}
