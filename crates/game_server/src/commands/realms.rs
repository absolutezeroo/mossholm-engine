//! `/realms [name]` (capability `mossholm.realms`; ADR 0109): which realms are open, with their players and their chunks, or how one
//! of the packs is and why it does not open. It opens none.

use bevy::prelude::*;
use game_protocol::{MAX_REPLY_ARG_BYTES, ReplyText};

use super::{AppCommandExt, CommandCall, CommandResult, joined};
use crate::command::{ArgKind, ArgSpec, ArgValue, CommandSpec};
use crate::realms::{RealmState, RealmUse, RealmsInUse, WorldRealms};
use crate::roles::REALMS;

pub(super) fn register(app: &mut App) {
    app.add_command(
        CommandSpec {
            name: "realms".to_owned(),
            description: "Say which realms are open, or how one is".to_owned(),
            capability: REALMS.to_owned(),
            args: vec![ArgSpec::optional("name", ArgKind::Word)],
        },
        realms,
    );
}

fn realms(
    In(call): In<CommandCall>,
    used: RealmsInUse<'_, '_>,
    named: Option<Res<'_, WorldRealms>>,
) -> CommandResult {
    let Some(named) = named.filter(|named| !named.packs().is_empty()) else {
        return Err(ReplyText::new("mossholm.realms.none", &[]));
    };
    let used = used.each();
    let beside = || used.iter().filter(|realm| !realm.number.is_main());
    let Some(ArgValue::Word(word)) = call.args.first() else {
        let open = joined(beside().map(|realm| {
            let RealmUse {
                players, chunks, ..
            } = realm;
            format!("{} {players}/{chunks}", named_whole(realm))
        }));
        let all = joined(named.packs().iter().map(|(name, _)| name));
        return Ok(if open.is_empty() {
            ReplyText::new("mossholm.realms.none_open", &[&all])
        } else {
            ReplyText::new("mossholm.realms.open", &[&open, &all])
        });
    };
    let Some(name) = named.packs().named(word) else {
        let all = joined(named.packs().iter().map(|(name, _)| name));
        return Err(ReplyText::new("mossholm.realms.unknown", &[word, &all]));
    };
    Ok(match named.state_of(name) {
        None => ReplyText::new("mossholm.realms.closed", &[name]),
        Some(Ok(RealmState::Opening)) => ReplyText::new("mossholm.realms.opening", &[name]),
        Some(Ok(RealmState::Open(number))) => {
            let of = beside().find(|realm| realm.number == number);
            let (players, chunks) = of.map_or((0, 0), |realm| (realm.players, realm.chunks));
            let (players, chunks) = (players.to_string(), chunks.to_string());
            ReplyText::new("mossholm.realms.is_open", &[name, &players, &chunks])
        }
        Some(Err(why)) => {
            // As much as a value holds, a land may be wrong in many ways: the log has all of it.
            let why = why.to_string();
            let why = why
                .get(..why.floor_char_boundary(MAX_REPLY_ARG_BYTES))
                .unwrap_or("");
            ReplyText::new("mossholm.realms.refused", &[name, why])
        }
    })
}

/// Its file, and whose it is among those of that file.
fn named_whole(realm: &RealmUse) -> String {
    if realm.key.is_empty() {
        realm.name.clone()
    } else {
        format!("{}[{}]", realm.name, realm.key)
    }
}

#[cfg(test)]
mod tests {
    use game_persistence::IdentityProvider;
    use game_sim::Tick;

    use super::super::particle::tests::said;
    use super::super::plugin;
    use super::*;
    use crate::realms::tests::{FLAT, realms_of};
    use crate::realms::{RealmLimits, RealmName};
    use crate::test_support::shipped_content;

    /// It tells how each is, and opens none.
    #[test]
    fn an_operator_sees_how_the_realms_are() {
        let mut app = App::new();
        app.add_plugins(plugin);
        let owner = IdentityProvider::LocalHost;
        assert_eq!(said(&mut app, owner, "realms"), "mossholm.realms.none");
        app.insert_resource(realms_of(&[("arena.ron", FLAT)], shipped_content().0));
        for (line, key) in [
            ("realms", "none_open"),
            ("realms arena", "closed"),
            ("realms mymod:arena", "closed"),
            ("realms cellar", "unknown"),
        ] {
            let answer = said(&mut app, owner, line);
            assert_eq!(answer, format!("mossholm.realms.{key}"), "{line}");
        }
        let arena = RealmName::only("mymod:arena");
        let mut realms = app.world_mut().resource_mut::<WorldRealms>();
        let asked = realms.ask(&arena, &RealmLimits::default(), Tick(1));
        assert_eq!(asked, Ok(RealmState::Opening));
        let answer = said(&mut app, owner, "realms arena");
        assert_eq!(answer, "mossholm.realms.opening");
        let other = said(&mut app, IdentityProvider::LanDevice, "realms");
        assert_eq!(other, "UnknownCommand");
    }
}
