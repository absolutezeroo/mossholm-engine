//! `/harm` headless: which names are harms, what it takes, and whom it spares.

use game_content::pack::parse_manifest;
use game_content::pack_rules::{HarmSource, load_harms};
use game_content::test_support::{GAME_DIR, GAME_HARM_FILES, GAME_MANIFEST, shipped};
use game_persistence::{IdentityKey, StoredGrants};
use game_protocol::{CommandFailure, CommandOutcome, PlayerId};
use game_sim::{GaugeNames, Gauges};
use lightyear::prelude::{ControlledBy, Lifetime};

use super::super::{Rights, ServerRights, plugin, run};
use super::*;
use crate::mechanisms::{FlowRules, TouchRules};
use crate::session::{LinkIdentity, Sessions};

/// The owner, with the shipped gauges and harms.
fn owner_app() -> (App, Entity, Entity) {
    let loaded = shipped();
    let manifest = parse_manifest(GAME_MANIFEST).unwrap();
    let source = HarmSource {
        dir: GAME_DIR,
        manifest: &manifest,
        files: &GAME_HARM_FILES,
    };
    let harms = load_harms(&[source], &loaded).unwrap();
    let names = GaugeNames(loaded.gauges.table());
    let rules = GaugeRules(Gauges::new(&loaded.gauges));
    let touch = TouchRules::new(&loaded.rules.touch, &harms, &loaded.registry);
    let bodies = BodyRules::new(FlowRules::default().into(), touch.into(), &names);
    let mut app = App::new();
    app.add_plugins(plugin)
        .init_resource::<crate::world::ChunkSaves>()
        .init_resource::<Sessions>()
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
    let entity = app.world_mut().spawn((owner, held)).id();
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

fn done(key: &str, args: &[&str]) -> CommandOutcome {
    CommandOutcome::Done(ReplyText::new(key, args))
}

fn life(app: &App, player: Entity) -> Option<i32> {
    let world = app.world();
    let number = world.resource::<GaugeNames>().named("life")?;
    let gauges = world.get::<PlayerGauges>(player)?;
    gauges.value(world.resource::<GaugeRules>(), number, 0)
}

#[test]
fn a_harm_takes_from_its_gauge_until_the_player_is_dead() {
    let (mut app, link, player) = owner_app();
    let burn = command(&mut app, link, "harm burn");
    assert_eq!(burn, done("mossholm.harm.done", &["burn", "1"]));
    let fall = command(&mut app, link, "harm mossholm_survival:fall 7");
    let args = ["mossholm_survival:fall", "7"];
    assert_eq!(fall, done("mossholm.harm.done", &args));
    assert_eq!(life(&app, player), Some(12_000));
    app.world_mut().entity_mut(player).insert(Dead::default());
    let spared = command(&mut app, link, "harm burn 2");
    assert_eq!(spared, done("mossholm.harm.spared", &["burn", "2"]));
    assert_eq!(life(&app, player), Some(12_000));
}

#[test]
fn a_name_that_is_no_harm_and_an_amount_that_is_none_are_refused() {
    let (mut app, link, player) = owner_app();
    let outcome = command(&mut app, link, "harm nothing");
    assert!(
        matches!(
            &outcome,
            CommandOutcome::Failed { failure: CommandFailure::Refused(text), .. }
                if text.key.as_str() == "mossholm.harm.unknown"
        ),
        "{outcome:?}"
    );
    for line in [
        "harm",
        "harm burn 0",
        "harm burn -3",
        "harm burn 99999999999",
    ] {
        let outcome = command(&mut app, link, line);
        assert!(matches!(outcome, CommandOutcome::Failed { .. }), "{line}");
    }
    assert_eq!(life(&app, player), Some(20_000));
}
