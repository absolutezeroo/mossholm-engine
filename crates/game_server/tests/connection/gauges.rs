//! Gauges told to clients (ADR 0086): to the player alone, as it enters and when one changes.

use game_net::IntentChannel;
use game_persistence::IdentityProvider;
use game_protocol::{ClientIntent, DeathPart, GaugesNow, MoveInput, WorldToClient};
use game_server::{ContentRules, ServerRights, TouchRules};
use game_sim::{GaugeNames, MoveAbilities, Statuses};
use lightyear::prelude::MessageSender;

use crate::commands::{command_replies, send_command};
use crate::support::{Net, NetOptions, Received, hold_buttons, server_player};

const MANIFEST: &str = r#"(id: "m", version: "0.1.0", api_version: 1,
    depends: [(id: "mossholm", version: "*")])"#;

/// Client: what it was told of its gauges.
fn told(net: &Net) -> Vec<GaugesNow> {
    let received = net.client.world().resource::<Received>();
    (received.messages.iter())
        .filter_map(|message| match message {
            WorldToClient::Gauges(now) => Some(now.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_player_is_told_as_it_enters_and_when_a_value_is_set() {
    let mut net = Net::with(NetOptions {
        allow_cheats: true,
        ..NetOptions::near()
    });
    net.step_until(|net| !told(net).is_empty());
    let life = net.server.world().resource::<GaugeNames>().named("life");
    let life = life.expect("the shipped pack has it");
    let value = |now: &GaugesNow| {
        let found = (now.gauges.as_slice().iter()).find(|one| usize::from(one.gauge) == life);
        found.map(|one| one.value)
    };
    assert_eq!(value(&told(&net)[0]), Some(20_000));
    let owner =
        (net.server.world().resource::<ServerRights>()).rights_of(IdentityProvider::LocalHost);
    net.server.world_mut().entity_mut(net.link).insert(owner);
    let before = told(&net).len();
    send_command(&mut net, 1, "gauge life 7");
    net.step_until(|net| !command_replies(net).is_empty() && told(net).len() > before);
    let last = told(&net).pop();
    assert_eq!(last.as_ref().and_then(value), Some(7_000));
    // Standing there changes no rate: nothing more is said.
    net.steps(30);
    assert_eq!(told(&net).pop(), last);
}

/// Client: how many deaths it was told of, and the words of the last.
fn deaths(net: &Net) -> (usize, Option<String>) {
    let received = net.client.world().resource::<Received>();
    let mut words = received
        .messages
        .iter()
        .filter_map(|message| match message {
            WorldToClient::Died { words, .. } => Some(words.as_ref().map(|words| words.as_str())),
            _ => None,
        });
    let count = words.clone().count();
    (count, words.next_back().flatten().map(str::to_owned))
}

/// Client: the harms of the last death it was told of, each with what it took.
fn led_to_it(net: &Net) -> Vec<(String, u32)> {
    let received = net.client.world().resource::<Received>();
    let lines = (received.messages.iter().rev()).find_map(|message| match message {
        WorldToClient::Died { lines, .. } => Some(lines.as_slice()),
        _ => None,
    });
    let harms = lines
        .into_iter()
        .flatten()
        .filter_map(|line| match &line.what {
            DeathPart::Harm { harm, taken } => Some((harm.as_str().to_owned(), *taken)),
            DeathPart::Ended { .. } => None,
        });
    harms.collect()
}

fn ask_back(net: &mut Net) {
    let mut client = net.client.world_mut().entity_mut(net.client_entity);
    let mut sender = client.get_mut::<MessageSender<ClientIntent>>().unwrap();
    sender.send::<IntentChannel>(ClientIntent::ComeBack);
}

/// The server has the harms of the shipped packs.
pub(crate) fn with_harms(net: &mut Net) {
    let shipped = game_content::test_support::shipped();
    let manifest = game_content::pack::parse_manifest(game_content::test_support::GAME_MANIFEST);
    let harms = game_content::pack_rules::HarmSource {
        dir: game_content::test_support::GAME_DIR,
        manifest: &manifest.unwrap(),
        files: &game_content::test_support::GAME_HARM_FILES,
    };
    let harms = game_content::pack_rules::load_harms(&[harms], &shipped).unwrap();
    let touch = TouchRules::new(&shipped.rules.touch, &harms, &shipped.registry);
    game_server::insert_content_rules(
        &mut net.server,
        std::sync::Arc::new(ContentRules {
            touch: touch.into(),
            ..ContentRules::default()
        }),
    );
}

/// From the harm to the new life, over the wire: told once what of, inert on both sides, back when it
/// asks and not before; asked alive, nothing happens.
#[test]
fn a_player_dies_and_comes_back_when_it_asks() {
    let mut net = Net::with(NetOptions {
        allow_cheats: true,
        ..NetOptions::near()
    });
    let own = net.own_player();
    with_harms(&mut net);
    let owner =
        (net.server.world().resource::<ServerRights>()).rights_of(IdentityProvider::LocalHost);
    net.server.world_mut().entity_mut(net.link).insert(owner);
    let inert_here = |net: &Net| {
        let abilities = net.client.world().get::<MoveAbilities>(own);
        abilities.is_some_and(|abilities| abilities.inert)
    };

    // Alive, it asks for nothing.
    ask_back(&mut net);
    net.steps(30);
    assert_eq!(deaths(&net), (0, None));

    send_command(&mut net, 1, "harm burn 100");
    net.step_until(|net| deaths(net).0 > 0 && inert_here(net));
    let words = Some("mossholm_survival.death.burn".to_owned());
    assert_eq!(deaths(&net), (1, words.clone()));
    assert_eq!(
        led_to_it(&net),
        [("mossholm_survival:burn".to_owned(), 20_000)]
    );
    // What it asks of its body does nothing.
    let (before, _, abilities) = server_player(&mut net);
    assert!(abilities.inert);
    hold_buttons(&mut net, MoveInput::FORWARD);
    net.steps(30);
    let (after, ..) = server_player(&mut net);
    assert_eq!((after.0.x, after.0.z), (before.0.x, before.0.z));
    assert_eq!(deaths(&net), (1, words));

    ask_back(&mut net);
    net.step_until(|net| !inert_here(net));
    let (_, _, abilities) = server_player(&mut net);
    assert!(!abilities.inert);
    let life = net.server.world().resource::<GaugeNames>().named("life");
    let life = life.expect("the shipped pack has it");
    let whole = |now: &GaugesNow| {
        let mut gauges = now.gauges.as_slice().iter();
        gauges.any(|one| usize::from(one.gauge) == life && one.value == 20_000)
    };
    net.step_until(|net| told(net).last().is_some_and(whole));
    net.steps(30);
    assert_eq!(deaths(&net).0, 1);
}

/// A status given on the server is predicted by its client: held on both sides, it walks slower there
/// too, and both are rid of it once its time is over.
#[test]
fn a_status_slows_its_player_on_both_sides_until_it_is_over() {
    let mut net = Net::with(NetOptions {
        allow_cheats: true,
        ..NetOptions::near()
    });
    let own = net.own_player();
    let shipped = game_content::test_support::shipped();
    let manifest = game_content::pack::parse_manifest(MANIFEST).unwrap();
    let statuses = game_content::pack_rules::StatusSource {
        dir: "content/m",
        manifest: &manifest,
        files: &[("held.ron", "(lasts_s: 2, body: (walk: -100))")],
        changes: &[],
    };
    let harms = game_content::harms::PackHarms::default();
    // The shipped fluids, blocks, items and gauges name statuses of their own pack: none is asked about here.
    let mut loaded = shipped;
    loaded.rules.fluids.clear();
    loaded.rules.consumed = Default::default();
    loaded.rules.responds = Default::default();
    loaded.rules.held = Default::default();
    loaded.gauges = Default::default();
    let statuses = game_content::pack_rules::load_statuses(&[statuses], &loaded, &harms).unwrap();
    game_server::insert_content_rules(
        &mut net.server,
        std::sync::Arc::new(ContentRules {
            statuses: statuses.into(),
            ..ContentRules::default()
        }),
    );
    let owner =
        (net.server.world().resource::<ServerRights>()).rights_of(IdentityProvider::LocalHost);
    net.server.world_mut().entity_mut(net.link).insert(owner);
    let here = |net: &Net| {
        let statuses = net.client.world().get::<Statuses>(own);
        statuses.is_some_and(|statuses| statuses.iter().len() == 1)
    };

    send_command(&mut net, 1, "status held");
    net.step_until(|net| here(net));
    hold_buttons(&mut net, MoveInput::FORWARD);
    // What the client had already asked for before it knew is behind it.
    net.steps(10);
    let (before, ..) = server_player(&mut net);
    net.steps(20);
    let (after, ..) = server_player(&mut net);
    assert_eq!((after.0.x, after.0.z), (before.0.x, before.0.z));

    net.step_until(|net| !here(net));
    net.steps(30);
    let (walked, ..) = server_player(&mut net);
    assert_ne!((walked.0.x, walked.0.z), (before.0.x, before.0.z));
}
