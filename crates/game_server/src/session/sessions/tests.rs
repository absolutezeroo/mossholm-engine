//! Who may join, how many new players an hour lets in, and the player of a link.

use super::*;

/// Refuse-new (INV-28): a second link of an identity joining or online gets no player; an
/// identity whose player left may join again.
#[test]
fn a_second_link_of_a_joining_or_online_identity_is_refused() {
    let identity = IdentityKey::dev_client(4);
    let other = IdentityKey::dev_client(5);
    let player = PlayerId::FIRST;
    let mut sessions = Sessions::default();
    assert_eq!(sessions.admit(&identity), Ok(()));

    sessions
        .joining
        .insert(identity.clone(), Entity::from_raw_u32(1).unwrap());
    assert_eq!(sessions.admit(&identity), Err(JoinRefusal::AlreadyJoining));
    assert_eq!(sessions.admit(&other), Ok(()));

    sessions.joining.clear();
    sessions.know(identity.clone(), player);
    sessions
        .online
        .insert(player, Entity::from_raw_u32(2).unwrap());
    assert_eq!(sessions.admit(&identity), Err(JoinRefusal::AlreadyOnline));

    sessions.online.clear();
    assert_eq!(sessions.admit(&identity), Ok(()), "its player left");
}

/// The limit of new players is given back every hour, across the wrap of the tick counter.
#[test]
fn new_players_are_counted_by_the_hour() {
    let start = Tick(u32::MAX - 10);
    let mut created = CreatedPlayers {
        since: start,
        ..CreatedPlayers::default()
    };
    let limits = JoinLimits {
        max_new_players_per_hour: 2,
        ..JoinLimits::default()
    };
    let mut take = |ticks: u32| created.take(Tick(start.0.wrapping_add(ticks)), None, &limits);
    assert!(take(0) && take(0));
    let hour = ticks_of_ms(HOUR_MS);
    assert!(!take(hour - 1));
    assert!(take(hour));
}

/// Failed before: the hour's new players were one budget for everybody, so one machine that made
/// identities up kept every newcomer out.
#[test]
fn one_address_has_its_share_of_the_new_players_and_no_more() {
    let limits = JoinLimits {
        max_new_players_per_hour: 10,
        max_new_players_per_hour_per_address: 3,
        ..JoinLimits::default()
    };
    let at = |last: u8| Some(IpAddr::from([192, 168, 1, last]));
    let mut created = CreatedPlayers::default();
    let mut take = |address| {
        (0..100)
            .filter(|_| created.take(Tick(1), address, &limits))
            .count()
    };
    assert_eq!(take(at(1)), 3);
    assert_eq!(take(at(2)), 3, "another machine has its own share");
    assert_eq!(take(None), 4, "no share, within the whole");
    assert_eq!(take(at(3)), 0, "the whole is used up");
    // As many entries as addresses that created a player, and none once the hour has passed.
    assert_eq!(created.by_address.len(), 2);
    let next = Tick(1 + ticks_of_ms(HOUR_MS));
    assert!(created.take(next, at(1), &limits));
    assert_eq!((created.count, created.by_address.len()), (1, 1));
}

// The link's player lookup (`Sessions::player_of_link`), used by the intent reader, the
// commands and the edit systems.

fn entity_at(raw: u32) -> Entity {
    Entity::from_raw_u32(raw).unwrap()
}

/// One online player, entity 10, controlled by link 1, under the identity `dev_client(4)`.
fn one_online_player() -> (Sessions, IdentityKey) {
    let identity = IdentityKey::dev_client(4);
    let player = PlayerId::FIRST;
    let mut sessions = Sessions::default();
    sessions.mark_known(identity.clone(), player);
    sessions.mark_online(player, entity_at(10));
    (sessions, identity)
}

fn owned_by_link_1(candidate: Entity) -> Option<Entity> {
    (candidate == entity_at(10)).then(|| entity_at(1))
}

#[test]
fn a_link_finds_the_player_its_identity_holds() {
    let (sessions, identity) = one_online_player();
    let id = LinkIdentity(identity);
    assert_eq!(
        sessions.player_of_link(entity_at(1), Some(&id), owned_by_link_1),
        Some(entity_at(10))
    );
}

/// INV-28: a second link of an online identity is refused a player of its own; its intents must
/// never act on the first link's player, which the identity alone would name.
#[test]
fn another_link_of_the_same_identity_finds_no_player() {
    let (sessions, identity) = one_online_player();
    let id = LinkIdentity(identity);
    assert_eq!(
        sessions.player_of_link(entity_at(2), Some(&id), owned_by_link_1),
        None
    );
}

#[test]
fn a_link_without_an_identity_or_an_online_player_finds_none() {
    let (sessions, _) = one_online_player();
    assert_eq!(
        sessions.player_of_link(entity_at(1), None, owned_by_link_1),
        None
    );
    // Its player's entity controlled by no link at all.
    let (sessions_no_owner, identity) = one_online_player();
    assert_eq!(
        sessions_no_owner.player_of_link(entity_at(1), Some(&LinkIdentity(identity)), |_| None),
        None
    );
    let stranger = LinkIdentity(IdentityKey::dev_client(5));
    assert_eq!(
        sessions.player_of_link(entity_at(1), Some(&stranger), owned_by_link_1),
        None
    );
    // Known this run but gone (left, or despawned).
    let identity = IdentityKey::dev_client(4);
    let mut offline = Sessions::default();
    offline.mark_known(identity.clone(), PlayerId::FIRST);
    assert_eq!(
        offline.player_of_link(entity_at(1), Some(&LinkIdentity(identity)), owned_by_link_1),
        None
    );
}
