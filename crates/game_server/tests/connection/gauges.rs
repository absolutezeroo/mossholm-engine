//! Gauges told to clients (ADR 0086): to the player alone, as it enters and when one changes.

use game_persistence::IdentityProvider;
use game_protocol::{GaugesNow, WorldToClient};
use game_server::ServerRights;
use game_sim::GaugeNames;

use crate::commands::{command_replies, send_command};
use crate::support::{Net, NetOptions, Received};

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
    let mut net = Net::with(NetOptions::near());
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
