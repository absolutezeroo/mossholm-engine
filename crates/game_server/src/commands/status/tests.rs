//! `/status` headless: which names are statuses, what giving one and taking it off answer.

use game_content::pack::parse_manifest;
use game_content::pack_rules::{HarmSource, StatusSource, load_harms, load_statuses};
use game_content::test_support::{
    GAME_DIR, GAME_HARM_FILES, GAME_MANIFEST, GAME_STATUS_FILES, shipped,
};
use game_persistence::{IdentityKey, StoredGrants};
use game_protocol::{CommandFailure, CommandOutcome, PlayerId};
use game_sim::{GaugeNames, Gauges, TICK_HZ};
use lightyear::prelude::{ControlledBy, Lifetime};

use super::super::{Rights, ServerRights, plugin, run};
use super::*;
use crate::mechanisms::{FlowRules, TouchRules};
use crate::session::{LinkIdentity, Sessions};

/// The owner, with the shipped statuses.
pub(in crate::commands) fn owner_app() -> (App, Entity, Entity) {
    let loaded = shipped();
    let manifest = parse_manifest(GAME_MANIFEST).unwrap();
    let harms = HarmSource {
        dir: GAME_DIR,
        manifest: &manifest,
        files: &GAME_HARM_FILES,
    };
    let harms = load_harms(&[harms], &loaded).unwrap();
    let statuses = StatusSource {
        dir: GAME_DIR,
        manifest: &manifest,
        files: &GAME_STATUS_FILES,
        changes: &[],
    };
    let statuses = load_statuses(&[statuses], &loaded, &harms).unwrap();
    let names = GaugeNames(loaded.gauges.table());
    let rules = GaugeRules(Gauges::new(&loaded.gauges));
    let touch = TouchRules::new(&loaded.rules.touch, &harms, &loaded.registry);
    let bodies = BodyRules::new(FlowRules::default().into(), touch.into(), &names)
        .with_statuses(&statuses, &names);
    let mut app = App::new();
    app.add_plugins(plugin)
        .init_resource::<crate::world::ChunkSaves>()
        .init_resource::<Sessions>()
        .init_resource::<Tick>()
        .init_resource::<WorldClock>();
    app.world_mut()
        .resource_mut::<ServerRights>()
        .cheats_allowed = true;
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
    let entity = app
        .world_mut()
        .spawn((owner, held, Statuses::default()))
        .id();
    app.insert_resource(names)
        .insert_resource(rules)
        .insert_resource(bodies);
    let mut sessions = app.world_mut().resource_mut::<Sessions>();
    sessions.mark_online(player, entity);
    sessions.mark_known(identity, player);
    (app, link, entity)
}

fn command(app: &mut App, link: Entity, line: &str) -> CommandOutcome {
    let rights = app.world().get::<Rights>(link).unwrap().clone();
    run(app.world_mut(), link, &rights, line, 256)
}

fn done(key: &str, name: &str) -> CommandOutcome {
    CommandOutcome::Done(ReplyText::new(key, &[name]))
}

/// The names of the player's statuses and the ticks each still lasts.
fn held(app: &App, player: Entity) -> Vec<(&str, Option<u32>)> {
    let statuses = app.world().get::<Statuses>(player).unwrap();
    (statuses.iter())
        .map(|held| (held.name.as_str(), held.left(Tick(1))))
        .collect()
}

#[test]
fn a_status_is_given_for_its_time_or_the_one_asked_and_taken_off() {
    let (mut app, link, player) = owner_app();
    let given = command(&mut app, link, "status slowness");
    assert_eq!(given, done("mossholm.status.given", "slowness"));
    let slowness = "mossholm_survival:slowness";
    assert_eq!(held(&app, player), [(slowness, Some(30 * TICK_HZ))]);
    let line = format!("status {slowness} 5");
    let given = command(&mut app, link, &line);
    assert_eq!(given, done("mossholm.status.given", slowness));
    assert_eq!(held(&app, player), [(slowness, Some(5 * TICK_HZ))]);
    let ended = command(&mut app, link, "status slowness 0");
    assert_eq!(ended, done("mossholm.status.ended", "slowness"));
    let ended = command(&mut app, link, "status slowness 0");
    assert_eq!(ended, done("mossholm.status.none", "slowness"));
    assert_eq!(held(&app, player), []);
}

#[test]
fn what_is_no_status_no_time_or_asked_by_the_dead_is_refused() {
    let (mut app, link, player) = owner_app();
    let refused = |outcome: &CommandOutcome, key: &str| {
        matches!(
            outcome,
            CommandOutcome::Failed { failure: CommandFailure::Refused(text), .. }
                if text.key.as_str() == key
        )
    };
    let outcome = command(&mut app, link, "status nothing");
    assert!(refused(&outcome, "mossholm.status.unknown"), "{outcome:?}");
    for line in [
        "status",
        "status poison -1",
        "status poison 99999999999",
        "status poison soon",
    ] {
        let outcome = command(&mut app, link, line);
        assert!(matches!(outcome, CommandOutcome::Failed { .. }), "{line}");
    }
    app.world_mut().entity_mut(player).insert(Dead::default());
    let outcome = command(&mut app, link, "status poison");
    assert!(refused(&outcome, "mossholm.gauge.dead"), "{outcome:?}");
    assert_eq!(held(&app, player), []);
}
