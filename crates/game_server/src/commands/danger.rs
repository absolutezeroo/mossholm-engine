//! `/danger [name]` (capability `mossholm.danger`; ADR 0108): says how dangerous this world is and how it may be, or has it be
//! so from then on, by the name of a file of `rules/dangers/` of its packs. A rule of the world and no cheat. Typed in a realm
//! beside the main one, it is of that realm, and `follow` undoes it there.

use crate::realm::EachOwn;
use bevy::prelude::*;
use game_content::dangers::PackDangers;
use game_persistence::MetaKey;
use game_protocol::ReplyText;

use super::follow::{FOLLOW, follow};
use super::{AppCommandExt, CommandCall, CommandResult, OwnPlayer, joined};
use crate::command::{ArgKind, ArgSpec, ArgValue, CommandSpec};
use crate::danger::WorldDanger;
use crate::roles::DANGER;
use crate::world::ChunkSaves;

pub(super) fn register(app: &mut App) {
    app.add_command(
        CommandSpec {
            name: "danger".to_owned(),
            description: "Say how dangerous this world is, or change it".to_owned(),
            capability: DANGER.to_owned(),
            args: vec![ArgSpec::optional("name", ArgKind::Word)],
        },
        danger,
    );
}

fn danger(
    In(call): In<CommandCall>,
    (own, mut dangers): (OwnPlayer<'_, '_>, EachOwn<'_, '_, WorldDanger>),
    (mut saves, mut commands): (ResMut<'_, ChunkSaves>, Commands<'_, '_>),
) -> CommandResult {
    let realm = own.realm(&call);
    let none = || ReplyText::new("mossholm.danger.none", &[]);
    let mut world = dangers.get_mut(realm).ok_or_else(none)?;
    let all = listed(world.all());
    // An argument left out is there too, as `Absent`: to ask changes nothing.
    let asked = match call.args.first() {
        Some(ArgValue::Word(word)) => Some(word),
        _ => None,
    };
    if let Some(word) = asked {
        let name = world.all().named(word).map(str::to_owned);
        // Unless a pack has one of that name.
        if name.is_none() && word == FOLLOW {
            return follow(&mut commands, &mut saves, realm, MetaKey::Danger);
        }
        let name = name.ok_or_else(|| ReplyText::new("mossholm.danger.unknown", &[word, &all]))?;
        if !world.change(&name, realm, &mut saves) {
            return Err(ReplyText::new("mossholm.saves.halted", &[]));
        }
    }
    let said = (world.name())
        .map(|name| ReplyText::new("mossholm.danger.now", &[short(world.all(), name), &all]));
    if asked.is_some() {
        dangers.is_its_own(realm);
    }
    said.ok_or_else(none)
}

/// `name` without its pack, or whole where that would name another too.
fn short<'a>(dangers: &PackDangers, name: &'a str) -> &'a str {
    let path = name.split_once(':').map_or(name, |(_, path)| path);
    if dangers.named(path) == Some(name) {
        path
    } else {
        name
    }
}

/// Every one from the calmest, each as the command takes it back, as many as a reply holds.
fn listed(dangers: &PackDangers) -> String {
    joined(
        dangers
            .listed()
            .into_iter()
            .map(|(name, _)| short(dangers, name)),
    )
}

#[cfg(test)]
mod tests {
    use crate::realm::MainState as _;
    use game_content::dangers::{DangerSource, load_dangers};
    use game_content::pack::parse_manifest;
    use game_persistence::IdentityProvider;
    use game_protocol::MAX_REPLY_ARG_BYTES;

    use super::super::particle::tests::said;
    use super::super::plugin;
    use super::*;
    use crate::danger::tests::dangers;

    /// No cheat: a world whose cheats are not allowed has the command.
    #[test]
    fn an_operator_says_how_dangerous_the_world_is() {
        let mut app = App::new();
        app.add_plugins(plugin)
            .init_resource::<crate::session::Sessions>()
            .init_resource::<ChunkSaves>()
            .insert_main(WorldDanger::opened(dangers(), None));
        for (line, key, now) in [
            ("danger", "now", "normal"),
            ("danger calm", "now", "calm"),
            ("danger grim", "unknown", "calm"),
            ("danger mossholm_survival:hard", "now", "hard"),
        ] {
            let answer = said(&mut app, IdentityProvider::LocalHost, line);
            assert_eq!(answer, format!("mossholm.danger.{key}"), "{line}");
            let name = app.world().main_state::<WorldDanger>().unwrap().name();
            assert_eq!(name, Some(&*format!("mossholm_survival:{now}")), "{line}");
        }
        let other = said(&mut app, IdentityProvider::LanDevice, "danger calm");
        assert_eq!(other, "UnknownCommand");
        app.world_mut().resource_mut::<ChunkSaves>().halt("a test");
        let halted = said(&mut app, IdentityProvider::LocalHost, "danger calm");
        assert_eq!(halted, "mossholm.saves.halted");
        let name = app.world().main_state::<WorldDanger>().unwrap().name();
        assert_eq!(name, Some("mossholm_survival:hard"));
        app.insert_main(WorldDanger::default());
        let none = said(&mut app, IdentityProvider::LocalHost, "danger");
        assert_eq!(none, "mossholm.danger.none");
    }

    /// These of packs `a` and `b`.
    fn of(a: &[(String, &str)], b: &[(String, &str)]) -> PackDangers {
        let manifest = |id: &str| {
            let text = format!(r#"(id: "{id}", version: "1.0.0", api_version: 1)"#);
            parse_manifest(&text).unwrap()
        };
        let (first, second) = (manifest("first"), manifest("second"));
        let own = |files: &[(String, &str)]| -> Vec<(String, String)> {
            (files.iter())
                .map(|(name, text)| (name.clone(), (*text).to_owned()))
                .collect()
        };
        let (a, b) = (own(a), own(b));
        let source = |manifest, files| DangerSource {
            dir: "content/x",
            manifest,
            files,
        };
        load_dangers(&[source(&first, &a), source(&second, &b)]).unwrap()
    }

    /// Two packs may have the same name: each is then said whole, as the command takes it.
    #[test]
    fn a_name_two_packs_have_is_said_whole() {
        let calm = || ("calm.ron".to_owned(), "()");
        let all = of(&[calm()], &[calm(), ("grim.ron".to_owned(), "(order: 1)")]);
        assert_eq!(listed(&all), "first:calm, second:calm, grim");
        assert_eq!(all.named("calm"), None);
    }

    /// A list that is too long ends at a whole name, and says that there are more.
    #[test]
    fn a_long_list_ends_at_a_whole_name() {
        let many: Vec<_> = (10..60)
            .map(|n| (format!("danger_{n}.ron"), "()"))
            .collect();
        let list = listed(&of(&many, &[]));
        assert!(list.len() <= MAX_REPLY_ARG_BYTES);
        let names = list.strip_suffix("...").unwrap();
        assert!(
            names
                .split(", ")
                .all(|name| name.len() == "danger_10".len()),
            "{list}"
        );
    }
}
