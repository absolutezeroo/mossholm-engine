//! The pure parts of joins: the timeout in ticks and refuse-new. The joins themselves run
//! against the real server and client in `tests/connection.rs`.

use super::*;

#[test]
fn the_load_timeout_is_rounded_up_to_whole_ticks() {
    // 30 ticks per second, 33.3 ms each.
    assert_eq!(JoinLimits::from_timeout_ms(10_000).load_timeout_ticks, 300);
    assert_eq!(JoinLimits::from_timeout_ms(100).load_timeout_ticks, 3);
    assert_eq!(JoinLimits::from_timeout_ms(1).load_timeout_ticks, 1);
    assert_eq!(
        JoinLimits::from_timeout_ms(0).load_timeout_ticks,
        1,
        "at least one tick"
    );
    assert_eq!(
        JoinLimits::default(),
        JoinLimits::from_timeout_ms(DEFAULT_PLAYER_LOAD_TIMEOUT_MS)
    );
}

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
    sessions.known.insert(identity.clone(), player);
    sessions
        .online
        .insert(player, Entity::from_raw_u32(2).unwrap());
    assert_eq!(sessions.admit(&identity), Err(JoinRefusal::AlreadyOnline));

    sessions.online.clear();
    assert_eq!(sessions.admit(&identity), Ok(()), "its player left");
}

/// A headless app running `advance_joins` alone, with player loads answered by hand and one
/// joining link of `identity`: the join state machine without lightyear.
fn joining_app(identity: &IdentityKey) -> (App, game_persistence::ManualPlayerLoads, Entity) {
    use game_sim::Tick;
    use game_voxel::SubBlockPos;
    use lightyear::prelude::RemoteId;

    let (loads, manual) = game_persistence::manual_player_loads(1);
    let mut app = App::new();
    app.insert_resource(Tick(0))
        .insert_resource(JoinLimits::default())
        .insert_resource(SpawnPoint(SubBlockPos::new(0, 0, 0)))
        .insert_resource(FlightPolicy::default())
        .insert_resource(EditLimits::default())
        .insert_resource(StreamingLimits::default())
        .insert_resource(WorldLimits::default())
        .insert_resource(WorldPlayerLoads(loads))
        .insert_resource(PlayerIds::default())
        .init_resource::<Sessions>()
        .init_resource::<ChunkSaves>()
        .add_systems(Update, advance_joins);
    let link = app
        .world_mut()
        .spawn((
            RemoteId(PeerId::Netcode(1)),
            Joining {
                identity: identity.clone(),
                started: Tick(0),
                load: None,
                retry_in: 0,
                view_request: None,
            },
        ))
        .id();
    app.world_mut()
        .resource_mut::<Sessions>()
        .joining
        .insert(identity.clone(), link);
    (app, manual, link)
}

/// INV-28: a rejoin of a player this run knows waits, without loading, until every save of
/// it is confirmed (its row would be older than what the server holds); then it loads.
#[test]
fn a_rejoin_loads_only_once_the_players_saves_are_confirmed() {
    let identity = IdentityKey::dev_client(1);
    let (mut app, manual, _) = joining_app(&identity);
    let player = PlayerId::FIRST;
    app.world_mut()
        .resource_mut::<Sessions>()
        .known
        .insert(identity.clone(), player);
    let row = game_persistence::NewPlayer {
        player,
        identity: identity.clone(),
        snapshot: PlayerSnapshot {
            pos: SubBlockPos::new(0, 0, 0),
            yaw: 0,
            flying: false,
        },
    };
    assert!(
        app.world_mut()
            .resource_mut::<ChunkSaves>()
            .record_new_player(row)
    );
    for _ in 0..5 {
        app.update();
    }
    assert!(manual.next().is_none(), "no load while unconfirmed");

    // Confirmed (here: a fresh resource with nothing unconfirmed): the load starts.
    app.insert_resource(ChunkSaves::default());
    app.update();
    let load = manual.next().expect("loaded once confirmed");
    assert_eq!(load.identity(), &identity);
}

/// Saves halting during a join refuse it: nothing is spawned, the join ends.
#[test]
fn a_join_is_refused_when_the_saves_halt_meanwhile() {
    let identity = IdentityKey::dev_client(1);
    let (mut app, manual, link) = joining_app(&identity);
    app.update();
    assert!(manual.next().is_some(), "loading");
    app.world_mut().resource_mut::<ChunkSaves>().halt("a test");
    app.update();
    let sessions = app.world().resource::<Sessions>();
    assert_eq!(sessions.refused_for(JoinRefusal::SavesHalted), 1);
    assert!(sessions.joining.is_empty());
    assert!(app.world().get::<Joining>(link).is_none());
}

/// A full load queue is tried again next tick, within the timeout: never a refusal.
#[test]
fn a_full_load_queue_is_tried_again() {
    let identity = IdentityKey::dev_client(1);
    let (mut app, manual, _) = joining_app(&identity);
    // The queue (capacity 1) is taken by another load.
    let other = app
        .world()
        .resource::<WorldPlayerLoads>()
        .0
        .try_load(IdentityKey::dev_client(9))
        .unwrap();
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(app.world().resource::<Sessions>().refused(), 0);
    assert_eq!(
        manual.next().unwrap().identity(),
        &IdentityKey::dev_client(9)
    );
    drop(other);
    app.update();
    assert_eq!(manual.next().unwrap().identity(), &identity, "tried again");
}

/// A transient error waits `chunk_load_retry_ticks` before the next load (a failing database
/// is not asked every tick).
#[test]
fn a_transient_error_backs_off_before_loading_again() {
    let identity = IdentityKey::dev_client(1);
    let (mut app, manual, _) = joining_app(&identity);
    app.update();
    manual
        .next()
        .unwrap()
        .answer(Err(DbError::Busy { pending: 1 }));
    app.update();
    let retry = app.world().resource::<WorldLimits>().load_retry_ticks();
    assert!(retry >= 1);
    for tick in 0..retry {
        app.update();
        assert!(
            manual.next().is_none(),
            "loaded during the back-off, tick {tick}"
        );
    }
    app.update();
    assert!(manual.next().is_some(), "loaded again after the back-off");
}

/// Review of S4c-5b: a loaded player this run knows under another identity is refused (its
/// load may predate that identity's join), never joined.
#[test]
fn a_player_known_under_another_identity_is_refused() {
    let identity = IdentityKey::dev_client(1);
    let (mut app, manual, _) = joining_app(&identity);
    let player = PlayerId::new(5).unwrap();
    app.world_mut()
        .resource_mut::<Sessions>()
        .known
        .insert(IdentityKey::local_host(), player);
    app.update();
    manual
        .next()
        .unwrap()
        .answer(Ok(PlayerLookup::Found(StoredPlayer {
            player,
            session: PlayerSession::FIRST,
            snapshot: PlayerSnapshot {
                pos: SubBlockPos::new(0, 0, 0),
                yaw: 0,
                flying: false,
            },
        })));
    app.update();
    let sessions = app.world().resource::<Sessions>();
    assert_eq!(
        sessions.refused_for(JoinRefusal::PlayerOfAnotherIdentity),
        1
    );
    assert_eq!(sessions.online(), 0);
}
