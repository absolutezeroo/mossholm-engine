//! The weather told to a client: when it enters the world, when a spell begins, when one is asked for,
//! and at no other time; and nothing of the secret it is drawn with.

use game_persistence::IdentityProvider;
use game_protocol::{WeatherNow, WorldToClient};
use game_server::ServerRights;
use game_sim::{Skies, TICK_HZ};

use crate::commands::{command_replies, send_command};
use crate::support::{Net, NetOptions, Received, WEATHER_SECRET};

/// Client: what it was told of the weather so far.
fn told(net: &Net) -> Vec<WeatherNow> {
    let received = net.client.world().resource::<Received>();
    (received.messages.iter())
        .filter_map(|message| match message {
            WorldToClient::Weather(weather) => Some(*weather),
            _ => None,
        })
        .collect()
}

#[test]
fn a_client_is_told_the_weather_as_it_enters_and_when_it_changes() {
    let mut net = Net::with(NetOptions {
        allow_cheats: true,
        ..NetOptions::near()
    });
    // Before any chunk.
    net.step_until(|net| net.received().1 > 0);
    let [entered] = told(&net)[..] else {
        panic!("{:?}", told(&net));
    };
    assert_eq!((entered.previous, entered.present.from), (None, 0));
    assert!(entered.next.is_some());
    net.steps(120);
    assert_eq!(told(&net).len(), 1, "nothing as time passes");

    // Without the right, nothing changes.
    send_command(&mut net, 1, "weather set storm");
    net.step_until(|net| command_replies(net).len() == 1);
    net.steps(5);
    assert_eq!(told(&net).len(), 1);

    let owner = net
        .server
        .world()
        .resource::<ServerRights>()
        .rights_of(IdentityProvider::LocalHost);
    net.server.world_mut().entity_mut(net.link).insert(owner);
    send_command(&mut net, 2, "weather set storm 1");
    net.step_until(|net| told(net).len() == 2);
    let asked = told(&net)[1];
    let skies = net.server.world().resource::<Skies>();
    let (_, rules) = skies.world().unwrap();
    let (name, _) = &rules.weathers[usize::from(asked.present.weather)];
    assert_eq!(name, "mossholm_survival:storm");
    assert_eq!(asked.previous, Some(entered.present));
    let next = asked.next.unwrap();
    assert_eq!(next.from, asked.present.from + u64::from(TICK_HZ));

    // It ends by itself: the spell after it is told, with the one that follows.
    net.step_until(|net| told(net).len() == 3);
    let ended = told(&net)[2];
    assert_eq!((ended.previous, ended.present), (Some(asked.present), next));
    assert!(ended.next.unwrap().from > next.from);
    net.steps(60);
    assert_eq!(told(&net).len(), 3);

    // Whatever was sent, the secret is not in it.
    let received = net.client.world().resource::<Received>();
    for message in &received.messages {
        // Every number of the message, as text.
        let sent = serde_json::to_string(message).unwrap();
        for part in WEATHER_SECRET.chunks_exact(8) {
            let bytes = serde_json::to_string(part).unwrap();
            let number = u64::from_le_bytes(part.try_into().unwrap()).to_string();
            for secret in [bytes.trim_matches(['[', ']']), &number] {
                assert!(!sent.contains(secret), "{message:?}");
            }
        }
    }
}
