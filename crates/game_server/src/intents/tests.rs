//! The link's player lookup of the intent reader. Routing itself runs against real links in
//! `tests/connection.rs` and `game_client`'s network tests.

use super::*;
use game_persistence::IdentityKey;
use game_protocol::PlayerId;

fn entity(raw: u32) -> Entity {
    Entity::from_raw_u32(raw).unwrap()
}

/// One online player, entity 10, controlled by link 1, under the identity `dev_client(4)`.
fn one_online_player() -> (Sessions, IdentityKey) {
    let identity = IdentityKey::dev_client(4);
    let player = PlayerId::FIRST;
    let mut sessions = Sessions::default();
    sessions.mark_known(identity.clone(), player);
    sessions.mark_online(player, entity(10));
    (sessions, identity)
}

fn owned_by_link_1(candidate: Entity) -> Option<Entity> {
    (candidate == entity(10)).then(|| entity(1))
}

#[test]
fn a_link_finds_the_player_its_identity_holds() {
    let (sessions, identity) = one_online_player();
    let id = LinkIdentity(identity);
    assert_eq!(
        player_of_link(&sessions, entity(1), Some(&id), owned_by_link_1),
        Some(entity(10))
    );
}

/// INV-28: a second link of an online identity is refused a player of its own; its intents must
/// never act on the first link's player, which the identity alone would name.
#[test]
fn another_link_of_the_same_identity_finds_no_player() {
    let (sessions, identity) = one_online_player();
    let id = LinkIdentity(identity);
    assert_eq!(
        player_of_link(&sessions, entity(2), Some(&id), owned_by_link_1),
        None
    );
}

#[test]
fn a_link_without_an_identity_or_an_online_player_finds_none() {
    let (sessions, _) = one_online_player();
    assert_eq!(
        player_of_link(&sessions, entity(1), None, owned_by_link_1),
        None
    );
    // Its player's entity controlled by no link at all.
    let (sessions_no_owner, identity) = one_online_player();
    assert_eq!(
        player_of_link(
            &sessions_no_owner,
            entity(1),
            Some(&LinkIdentity(identity)),
            |_| None
        ),
        None
    );
    let stranger = LinkIdentity(IdentityKey::dev_client(5));
    assert_eq!(
        player_of_link(&sessions, entity(1), Some(&stranger), owned_by_link_1),
        None
    );
    // Known this run but gone (left, or despawned).
    let identity = IdentityKey::dev_client(4);
    let mut offline = Sessions::default();
    offline.mark_known(identity.clone(), PlayerId::FIRST);
    assert_eq!(
        player_of_link(
            &offline,
            entity(1),
            Some(&LinkIdentity(identity)),
            owned_by_link_1
        ),
        None
    );
}
