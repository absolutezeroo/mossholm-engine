//! Particles and sounds told to clients (ADR 0083, ADR 0084): to those near the place alone, and once.

use game_persistence::IdentityProvider;
use game_protocol::{StartsAt, WorldToClient};
use game_server::ServerRights;
use game_voxel::BlockPos;

use crate::commands::{command_replies, send_command};
use crate::support::{Net, NetOptions, Received};

/// Client: the effects and the sounds it was told of, and where.
fn told(net: &Net) -> Vec<(String, StartsAt)> {
    let received = net.client.world().resource::<Received>();
    (received.messages.iter())
        .filter_map(|message| match message {
            WorldToClient::Particles(started) => {
                Some((started.effect.as_str().to_owned(), started.at))
            }
            WorldToClient::Sound(started) => Some((started.sound.as_str().to_owned(), started.at)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_client_near_the_place_is_told_once() {
    let mut net = Net::with(NetOptions::near());
    net.step_until(|net| net.received().1 > 0);
    // Without the right, nothing starts.
    send_command(&mut net, 1, "particle a:b");
    net.step_until(|net| command_replies(net).len() == 1);
    let owner =
        (net.server.world().resource::<ServerRights>()).rights_of(IdentityProvider::LocalHost);
    net.server.world_mut().entity_mut(net.link).insert(owner);
    // Farther than any effect is seen, then where its player is.
    send_command(&mut net, 2, "particle a:far 100000 0 0");
    send_command(&mut net, 3, "particle a:b");
    send_command(&mut net, 4, "sound a:far 100000 0 0");
    send_command(&mut net, 5, "sound a:c");
    net.step_until(|net| told(net).len() >= 2);
    net.steps(10);
    let told = told(&net);
    let [
        (effect, StartsAt::Point(at)),
        (sound, StartsAt::Point(from)),
    ] = told.as_slice()
    else {
        panic!("{told:?}");
    };
    assert_eq!((effect.as_str(), sound.as_str()), ("a:b", "a:c"));
    assert_eq!(at, from);
    assert_ne!(at.block(), BlockPos::new(100_000, 0, 0));
}
