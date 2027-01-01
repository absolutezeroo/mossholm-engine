//! `/gauge` headless: who may, which names are gauges, what it answers and what it sets.

use game_content::gauges::{GaugeBounds, GaugeSource, load_gauges};
use game_content::pack::parse_manifest;
use game_persistence::{IdentityKey, StoredGrants};
use game_protocol::{CommandFailure, CommandOutcome, PlayerId};
use game_sim::Gauges;
use lightyear::prelude::{ControlledBy, Lifetime};

use super::super::{Rights, ServerRights, plugin, run};
use super::*;
use crate::session::{LinkIdentity, Sessions};

/// The owner, whose gauges are `a:heat` (-10 to 10, starting at 0.5), `a:life` (0 to 20) and `b:heat`.
fn owner_app(cheats: bool) -> (App, Entity, Entity) {
    let packs = ["a", "b"].map(|id| {
        parse_manifest(&format!(
            r#"(id: "{id}", version: "0.1.0", api_version: 1)"#
        ))
        .unwrap()
    });
    let files: [&[(&str, &str)]; 2] = [
        &[
            ("heat.ron", "(min: -10, max: 10, start: 0.5)"),
            ("life.ron", "(max: 20)"),
        ],
        &[("heat.ron", "(max: 1)")],
    ];
    let sources: Vec<_> = (packs.iter().zip(files))
        .map(|(manifest, files)| GaugeSource {
            dir: "content",
            manifest,
            files,
            changes: &[],
        })
        .collect();
    let gauges = load_gauges(&sources).unwrap().gauges;
    let names = GaugeNames(gauges.table());
    let rules = GaugeRules(Gauges::new(&gauges));
    let mut app = App::new();
    app.add_plugins(plugin)
        .init_resource::<crate::world::ChunkSaves>()
        .init_resource::<Sessions>()
        .init_resource::<WorldClock>();
    app.world_mut()
        .resource_mut::<ServerRights>()
        .cheats_allowed = cheats;
    let identity = IdentityKey::local_host();
    let player = PlayerId::new(1).unwrap();
    let rights = app.world().resource::<ServerRights>().rights_with(
        identity.provider(),
        &StoredGrants::default(),
        0,
    );
    let link = app
        .world_mut()
        .spawn((rights, LinkIdentity(identity.clone())))
        .id();
    let owner = ControlledBy {
        owner: link,
        lifetime: Lifetime::SessionBased,
    };
    let held = PlayerGauges::entering(&rules, &names, &[], 0);
    let entity = app.world_mut().spawn((owner, held)).id();
    app.insert_resource(names).insert_resource(rules);
    let mut sessions = app.world_mut().resource_mut::<Sessions>();
    sessions.mark_online(player, entity);
    sessions.mark_known(identity, player);
    (app, link, entity)
}

fn command(app: &mut App, link: Entity, line: &str) -> CommandOutcome {
    let rights = app.world().get::<Rights>(link).unwrap().clone();
    run(app.world_mut(), link, &rights, line, 256)
}

fn done(key: &str, args: &[&str]) -> CommandOutcome {
    CommandOutcome::Done(ReplyText::new(key, args))
}

fn unknown(outcome: &CommandOutcome) -> bool {
    matches!(
        outcome,
        CommandOutcome::Failed { failure: CommandFailure::Refused(text), .. }
            if text.key.as_str() == "mossholm.gauge.unknown"
    )
}

#[test]
fn a_gauge_is_read_and_set_within_its_bounds() {
    let (mut app, link, _) = owner_app(true);
    for (line, key, args) in [
        ("gauge life", "mossholm.gauge.is", ["life", "20"]),
        ("gauge a:heat", "mossholm.gauge.is", ["a:heat", "0.5"]),
        ("gauge life 7", "mossholm.gauge.set", ["life", "7"]),
        ("gauge life", "mossholm.gauge.is", ["life", "7"]),
        ("gauge a:life 999", "mossholm.gauge.set", ["a:life", "20"]),
        ("gauge a:heat -999", "mossholm.gauge.set", ["a:heat", "-10"]),
    ] {
        assert_eq!(command(&mut app, link, line), done(key, &args), "{line}");
    }
}

#[test]
fn a_dead_player_s_gauge_is_read_and_not_set() {
    let (mut app, link, player) = owner_app(true);
    app.world_mut().entity_mut(player).insert(Dead::default());
    let set = command(&mut app, link, "gauge life 7");
    assert!(
        matches!(
            &set,
            CommandOutcome::Failed { failure: CommandFailure::Refused(text), .. }
                if text.key.as_str() == "mossholm.gauge.dead"
        ),
        "{set:?}"
    );
    let read = command(&mut app, link, "gauge life");
    assert_eq!(read, done("mossholm.gauge.is", &["life", "20"]));
}

#[test]
fn a_name_that_is_none_or_two_is_refused_and_a_value_must_be_whole() {
    let (mut app, link, _) = owner_app(true);
    // `heat` is two packs'.
    for line in ["gauge heat", "gauge b:life", "gauge nothing 3"] {
        let outcome = command(&mut app, link, line);
        assert!(unknown(&outcome), "{line}: {outcome:?}");
    }
    for line in [
        "gauge",
        "gauge life much",
        "gauge life 1.5",
        "gauge life 99999999999",
    ] {
        let outcome = command(&mut app, link, line);
        assert!(
            matches!(outcome, CommandOutcome::Failed { .. }) && !unknown(&outcome),
            "{line}: {outcome:?}"
        );
    }
    assert_eq!(
        command(&mut app, link, "gauge life"),
        done("mossholm.gauge.is", &["life", "20"])
    );
}

#[test]
fn a_world_without_cheats_has_no_such_command() {
    let (mut app, link, _) = owner_app(false);
    let outcome = command(&mut app, link, "gauge life 1");
    assert!(
        matches!(
            outcome,
            CommandOutcome::Failed {
                failure: CommandFailure::UnknownCommand,
                ..
            }
        ),
        "{outcome:?}"
    );
}

#[test]
fn a_value_is_written_as_a_person_reads_it() {
    for (value, expected) in [
        (0, "0"),
        (12_000, "12"),
        (12_500, "12.5"),
        (-250, "-0.25"),
        (1, "0.001"),
        (
            GaugeBounds {
                min: i32::MIN,
                max: 0,
            }
            .min,
            "-2147483.648",
        ),
    ] {
        assert_eq!(shown(value), expected);
    }
}

/// `/vitals`, beside the gauges it tells of; the words themselves are tested with `gauges::explain`.
#[test]
fn vitals_tell_what_a_gauge_does() {
    let (mut app, link, _) = owner_app(true);
    app.init_resource::<crate::gauges::BodyRules>()
        .insert_resource(game_sim::Tick(0));
    let said = |text| {
        let mut args = [""; 8];
        args[0] = text;
        done("mossholm.vitals.said", &args)
    };
    assert_eq!(
        command(&mut app, link, "vitals life"),
        said("life 20 of 20")
    );
    assert_eq!(
        command(&mut app, link, "vitals a:heat"),
        said("heat 0.5 of 10")
    );
    let CommandOutcome::Done(all) = command(&mut app, link, "vitals") else {
        panic!("it is refused");
    };
    let all: String = (all.args.as_slice().iter())
        .map(|arg| arg.as_str())
        .collect();
    assert_eq!(
        all,
        "heat 0.5 of 10; life 20 of 20; heat 1 of 1; doing: nothing they ask about"
    );
    assert!(unknown(&command(&mut app, link, "vitals nothing")));
}
