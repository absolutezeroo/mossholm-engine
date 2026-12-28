//! The pure parts of joins: the timeout in ticks and refuse-new. The joins themselves run
//! against the real server and client in `tests/connection/players.rs`.

use game_persistence::{DbError, PlayerLookup, StoredPlayer};
use game_protocol::MoveInput;
use game_sim::{MoveAbilities, MoveState};
use lightyear::prelude::PeerId;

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
    sessions.know(identity.clone(), player);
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
        .init_resource::<game_sim::Bodies>()
        .insert_resource(SpawnPoint(SubBlockPos::new(0, 0, 0)))
        .insert_resource(EditLimits::default())
        .insert_resource(StreamingLimits::default())
        .insert_resource(WorldLimits::default())
        .insert_resource(WorldPlayerLoads(loads))
        .insert_resource(PlayerIds::default())
        .init_resource::<Sessions>()
        .init_resource::<ChunkSaves>()
        .init_resource::<WorldClock>()
        .add_systems(Update, advance_joins);
    let link = app
        .world_mut()
        .spawn((
            RemoteId(PeerId::Netcode(1)),
            LinkPhase::Ready,
            MessageSender::<PreGameToClient>::default(),
            Joining {
                identity: identity.clone(),
                address: None,
                started: Tick(0),
                load: None,
                retry_in: 0,
                view_request: None,
                load_events: 0,
                wait_for: None,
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
        .know(identity.clone(), player);
    let row = game_persistence::NewPlayer {
        player,
        identity: identity.clone(),
        snapshot: PlayerSnapshot {
            pos: SubBlockPos::new(0, 0, 0),
            yaw: 0,
            flying: false,
            noclip: false,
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

/// Saves halting during a join refuse it: nothing is spawned, the join ends, and the link is
/// refused with the reason its client is told.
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
    assert_eq!(
        app.world().get::<LinkPhase>(link),
        Some(&LinkPhase::Refused(RefusalReason::NotSaving))
    );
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
        .know(IdentityKey::local_host(), player);
    app.update();
    manual
        .next()
        .unwrap()
        .answer(Ok(PlayerLookup::Found(StoredPlayer {
            items: Vec::new(),
            player,
            session: PlayerSession::FIRST,
            snapshot: PlayerSnapshot {
                pos: SubBlockPos::new(0, 0, 0),
                yaw: 0,
                flying: false,
                noclip: false,
            },
            grants: game_persistence::StoredGrants::default(),
            gauges: Vec::new(),
            statuses: Vec::new(),
            cooldowns: Vec::new(),
            mode: None,
        })));
    app.update();
    let sessions = app.world().resource::<Sessions>();
    assert_eq!(
        sessions.refused_for(JoinRefusal::PlayerOfAnotherIdentity),
        1
    );
    assert_eq!(sessions.online(), 0);
}

/// Failed before: the identities of a run were never forgotten, so a server's memory followed
/// everyone that ever came.
#[test]
fn players_that_left_are_forgotten_once_their_saves_are_confirmed() {
    let (loads, _manual) = game_persistence::manual_player_loads(1);
    let mut app = App::new();
    app.insert_resource(WorldPlayerLoads(loads))
        .init_resource::<Sessions>()
        .init_resource::<ChunkSaves>()
        .add_observer(end_session)
        .add_systems(Update, forget_players_that_left);
    let join = |app: &mut App, raw: u32| {
        let player = PlayerId::new(raw).unwrap();
        let entity = app
            .world_mut()
            .spawn(SessionPlayer {
                player,
                session: PlayerSession::FIRST,
            })
            .id();
        let mut sessions = app.world_mut().resource_mut::<Sessions>();
        sessions.know(IdentityKey::dev_client(u64::from(raw)), player);
        sessions.online.insert(player, entity);
        entity
    };
    join(&mut app, 1);
    for raw in 2..=1_000 {
        let player = join(&mut app, raw);
        app.world_mut().despawn(player);
        app.update();
    }
    // Its rows are not confirmed: a load would be older than what the server holds (INV-28).
    let unsaved = join(&mut app, 1_001);
    let row = game_persistence::NewPlayer {
        player: PlayerId::new(1_001).unwrap(),
        identity: IdentityKey::dev_client(1_001),
        snapshot: PlayerSnapshot {
            pos: SubBlockPos::new(0, 0, 0),
            yaw: 0,
            flying: false,
            noclip: false,
        },
    };
    assert!(
        app.world_mut()
            .resource_mut::<ChunkSaves>()
            .record_new_player(row)
    );
    app.world_mut().despawn(unsaved);
    app.update();
    let known = |app: &App| {
        let sessions = app.world().resource::<Sessions>();
        assert_eq!(sessions.known.len(), sessions.identities.len());
        sessions.known.values().copied().collect::<Vec<_>>()
    };
    assert_eq!(
        known(&app),
        [PlayerId::FIRST, PlayerId::new(1_001).unwrap()],
        "the player present and the one not confirmed"
    );

    // Confirmed (here: a fresh resource with nothing unconfirmed).
    app.insert_resource(ChunkSaves::default());
    app.update();
    assert_eq!(known(&app), [PlayerId::FIRST]);
    assert!(app.world().resource::<Sessions>().leaving.is_empty());
}

/// Failed before: every identity never seen got a player, whose rows stay for good.
#[test]
fn past_the_limit_of_the_hour_a_login_creates_no_player() {
    let identity = IdentityKey::dev_client(1);
    let (mut app, manual, link) = joining_app(&identity);
    let limits = JoinLimits {
        max_new_players_per_hour: 1,
        ..JoinLimits::default()
    };
    app.insert_resource(limits);
    assert!(
        app.world_mut()
            .resource_mut::<Sessions>()
            .created
            .take(Tick(0), None, &limits),
        "the hour's first"
    );
    app.update();
    manual.next().unwrap().answer(Ok(PlayerLookup::Absent));
    app.update();
    let sessions = app.world().resource::<Sessions>();
    assert_eq!(sessions.refused_for(JoinRefusal::TooManyNewPlayers), 1);
    assert_eq!((sessions.online(), sessions.known.len()), (0, 0));
    assert_eq!(
        app.world().get::<LinkPhase>(link),
        Some(&LinkPhase::Refused(RefusalReason::PlayerUnavailable))
    );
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

/// The address of the link is the one counted, and past its share the client is told.
#[test]
fn past_the_share_of_its_address_a_login_creates_no_player() {
    let address = Some(IpAddr::from([192, 168, 1, 20]));
    let (mut app, manual, link) = joining_app(&IdentityKey::dev_client(1));
    let limits = JoinLimits {
        max_new_players_per_hour_per_address: 1,
        ..JoinLimits::default()
    };
    app.insert_resource(limits);
    app.world_mut().get_mut::<Joining>(link).unwrap().address = address;
    let mut sessions = app.world_mut().resource_mut::<Sessions>();
    assert!(sessions.created.take(Tick(0), address, &limits));
    app.update();
    manual.next().unwrap().answer(Ok(PlayerLookup::Absent));
    app.update();
    let sessions = app.world().resource::<Sessions>();
    assert_eq!(sessions.refused_for(JoinRefusal::TooManyNewPlayers), 1);
    assert_eq!(
        app.world().get::<LinkPhase>(link),
        Some(&LinkPhase::Refused(RefusalReason::PlayerUnavailable))
    );
}

/// A returning player gets the rights its stored role and grants give, and the
/// link keeps what is stored; a grant that ended and a role this run does not define count
/// for nothing. Without the server's rights (an app without commands) it gets none.
#[test]
fn a_returning_player_gets_its_stored_role_and_grants() {
    use crate::commands::{Rights, ServerRights, StoredRights};
    use game_persistence::{StoredCapability, StoredGrants};

    let grants = |role: &str| StoredGrants {
        role: Some(role.to_owned()),
        capabilities: vec![
            StoredCapability {
                name: "mossholm.role.assign".to_owned(),
                expires_ms: None,
            },
            StoredCapability {
                name: "mossholm.capability.grant".to_owned(),
                expires_ms: Some(1),
            },
        ],
    };
    let spawn = |app: &mut App, manual: &game_persistence::ManualPlayerLoads, grants| {
        app.update();
        manual
            .next()
            .unwrap()
            .answer(Ok(PlayerLookup::Found(StoredPlayer {
                items: Vec::new(),
                player: PlayerId::new(5).unwrap(),
                session: PlayerSession::FIRST,
                snapshot: PlayerSnapshot {
                    pos: SubBlockPos::new(0, 0, 0),
                    yaw: 0,
                    flying: false,
                    noclip: false,
                },
                grants,
                gauges: Vec::new(),
                statuses: Vec::new(),
                cooldowns: Vec::new(),
                mode: None,
            })));
        app.update();
    };

    let identity = IdentityKey::dev_client(1);
    let (mut app, manual, link) = joining_app(&identity);
    app.insert_resource(ServerRights::builtin());
    spawn(&mut app, &manual, grants("moderator"));
    let server = app.world().resource::<ServerRights>();
    let id = |name: &str| server.capabilities.id(name).unwrap();
    let rights = app.world().get::<Rights>(link).expect("rights at spawn");
    assert_eq!((rights.role.as_str(), rights.rank), ("moderator", 200));
    assert!(
        rights.capabilities.contains(id("mossholm.kick")),
        "the role's"
    );
    assert!(
        rights.capabilities.contains(id("mossholm.role.assign")),
        "its grant"
    );
    assert!(
        !rights
            .capabilities
            .contains(id("mossholm.capability.grant")),
        "a grant that ended"
    );
    assert_eq!(
        app.world().get::<StoredRights>(link),
        Some(&StoredRights(grants("moderator")))
    );

    // A role this run does not define: the default one, its grants still counted.
    let (mut app, manual, link) = joining_app(&identity);
    app.insert_resource(ServerRights::builtin());
    spawn(&mut app, &manual, grants("retired_role"));
    let rights = app.world().get::<Rights>(link).unwrap();
    assert_eq!(rights.role, crate::roles::PLAYER);

    // No server rights: no rights at all.
    let (mut app, manual, link) = joining_app(&identity);
    spawn(&mut app, &manual, grants("moderator"));
    assert!(app.world().get::<Rights>(link).is_none());
}

/// Of a death only the empty gauge is saved: its player is dead as soon as it is there, before
/// anything it asks is read.
#[test]
fn a_player_who_left_dead_is_dead_as_it_enters() {
    use crate::gauges::Dead;
    use game_persistence::StoredGauge;

    for (value, dead) in [(0, true), (1, false)] {
        let (mut app, manual, _) = joining_app(&IdentityKey::dev_client(1));
        let gauges = game_content::test_support::shipped().gauges;
        app.insert_resource(GaugeNames(gauges.table()))
            .insert_resource(GaugeRules(game_sim::Gauges::new(&gauges)));
        app.update();
        let row = StoredGauge {
            gauge: "mossholm_survival:life".to_owned(),
            value,
        };
        manual
            .next()
            .unwrap()
            .answer(Ok(PlayerLookup::Found(StoredPlayer {
                items: Vec::new(),
                player: PlayerId::new(5).unwrap(),
                session: PlayerSession::FIRST,
                snapshot: PlayerSnapshot {
                    pos: SubBlockPos::new(0, 0, 0),
                    yaw: 0,
                    flying: false,
                    noclip: false,
                },
                grants: game_persistence::StoredGrants::default(),
                gauges: vec![row],
                statuses: Vec::new(),
                cooldowns: Vec::new(),
                mode: None,
            })));
        app.update();
        let world = app.world_mut();
        let mut players = world.query::<(&MoveAbilities, Has<Dead>)>();
        let (abilities, found) = players.single(world).unwrap();
        assert_eq!((abilities.inert, found), (dead, dead), "{value}");
    }
}

/// Review of D5-5b2 (INV-28): a permission change of the player committed while its load was
/// in flight makes the answer stale: thrown away, the player is loaded again and spawns with
/// the new grants (it spawned with the old ones before the fix: a demoted admin kept its
/// role, and a later revoke from that stale view halted the saves).
#[test]
fn a_load_that_predates_a_permission_change_is_loaded_again() {
    use crate::commands::{Rights, ServerRights};
    use game_persistence::{
        Outcome, PermissionActor, PermissionChange, Reply, Request, RequestId, StoredGrants,
    };

    let player = PlayerId::new(5).unwrap();
    let found = |grants: StoredGrants| {
        Ok(PlayerLookup::Found(StoredPlayer {
            items: Vec::new(),
            player,
            session: PlayerSession::FIRST,
            snapshot: PlayerSnapshot {
                pos: SubBlockPos::new(0, 0, 0),
                yaw: 0,
                flying: false,
                noclip: false,
            },
            grants,
            gauges: Vec::new(),
            statuses: Vec::new(),
            cooldowns: Vec::new(),
            mode: None,
        }))
    };
    let identity = IdentityKey::dev_client(1);
    let (mut app, manual, link) = joining_app(&identity);
    app.insert_resource(ServerRights::builtin());
    app.update();
    let stale = manual.next().expect("the load started");

    // Meanwhile a change of that player is recorded, sent and committed.
    {
        let mut saves = app.world_mut().resource_mut::<ChunkSaves>();
        assert!(saves.record_permission_change(PermissionChange::SetRole {
            actor: PermissionActor::Console,
            target: player,
            role: "moderator".to_owned(),
        }));
        saves.send_with(
            &crate::world::ChunkMessages::default(),
            crate::world::SaveSchedule {
                budget: 0,
                age_ticks: u32::MAX,
                max_journal_rows: usize::MAX,
                now: game_sim::Tick(0),
                clock: None,
            },
            |request| {
                assert!(matches!(request, Request::CommitTick(_)));
                Ok(RequestId(1))
            },
        );
        assert!(saves.on_reply(&Reply {
            id: RequestId(1),
            result: Ok(Outcome::TickCommitted(Vec::new())),
        }));
    }
    // The answer the reader read before that commit: the old grants.
    stale.answer(found(StoredGrants::default()));
    app.update();
    assert!(
        app.world().get::<Rights>(link).is_none(),
        "the stale answer spawned"
    );
    assert_eq!(app.world().resource::<Sessions>().online(), 0);
    app.update();
    let fresh = manual.next().expect("loaded again");
    fresh.answer(found(StoredGrants {
        role: Some("moderator".to_owned()),
        capabilities: Vec::new(),
    }));
    app.update();
    let rights = app.world().get::<Rights>(link).expect("spawned");
    assert_eq!(rights.role, "moderator");
}

/// The same race the other way round: a change recorded and sent before the load started,
/// committed after it (the reader may have read before the commit). Only the confirmation
/// dates it: the answer is thrown away all the same.
#[test]
fn a_load_that_predates_the_commit_of_an_earlier_change_is_loaded_again() {
    use crate::commands::{Rights, ServerRights};
    use game_persistence::{
        Outcome, PermissionActor, PermissionChange, Reply, Request, RequestId, StoredGrants,
    };

    let player = PlayerId::new(5).unwrap();
    let found = |grants: StoredGrants| {
        Ok(PlayerLookup::Found(StoredPlayer {
            items: Vec::new(),
            player,
            session: PlayerSession::FIRST,
            snapshot: PlayerSnapshot {
                pos: SubBlockPos::new(0, 0, 0),
                yaw: 0,
                flying: false,
                noclip: false,
            },
            grants,
            gauges: Vec::new(),
            statuses: Vec::new(),
            cooldowns: Vec::new(),
            mode: None,
        }))
    };
    let identity = IdentityKey::dev_client(1);
    let (mut app, manual, link) = joining_app(&identity);
    app.insert_resource(ServerRights::builtin());
    {
        let mut saves = app.world_mut().resource_mut::<ChunkSaves>();
        assert!(saves.record_permission_change(PermissionChange::SetRole {
            actor: PermissionActor::Console,
            target: player,
            role: "moderator".to_owned(),
        }));
        saves.send_with(
            &crate::world::ChunkMessages::default(),
            crate::world::SaveSchedule {
                budget: 0,
                age_ticks: u32::MAX,
                max_journal_rows: usize::MAX,
                now: game_sim::Tick(0),
                clock: None,
            },
            |request| {
                assert!(matches!(request, Request::CommitTick(_)));
                Ok(RequestId(1))
            },
        );
    }
    // The identity is new to this run: nothing tells the join to wait, the load starts.
    app.update();
    let stale = manual.next().expect("the load started");
    assert!(
        app.world_mut()
            .resource_mut::<ChunkSaves>()
            .on_reply(&Reply {
                id: RequestId(1),
                result: Ok(Outcome::TickCommitted(Vec::new())),
            })
    );
    stale.answer(found(StoredGrants::default()));
    app.update();
    assert!(
        app.world().get::<Rights>(link).is_none(),
        "the stale answer spawned"
    );
    app.update();
    manual
        .next()
        .expect("loaded again")
        .answer(found(StoredGrants {
            role: Some("moderator".to_owned()),
            capabilities: Vec::new(),
        }));
    app.update();
    assert_eq!(app.world().get::<Rights>(link).unwrap().role, "moderator");
}

/// Review of D5-5c2a: a configured admin spawns admin (the join passes its number).
#[test]
fn a_configured_admin_spawns_admin() {
    use crate::commands::{Rights, ServerRights};
    let identity = IdentityKey::dev_client(1);
    let (mut app, manual, link) = joining_app(&identity);
    let mut rights = ServerRights::builtin();
    rights.initial_admins.insert(PlayerId::new(5).unwrap());
    app.insert_resource(rights);
    app.update();
    manual
        .next()
        .unwrap()
        .answer(Ok(PlayerLookup::Found(StoredPlayer {
            items: Vec::new(),
            player: PlayerId::new(5).unwrap(),
            session: PlayerSession::FIRST,
            snapshot: PlayerSnapshot {
                pos: SubBlockPos::new(0, 0, 0),
                yaw: 0,
                flying: false,
                noclip: false,
            },
            grants: game_persistence::StoredGrants::default(),
            gauges: Vec::new(),
            statuses: Vec::new(),
            cooldowns: Vec::new(),
            mode: None,
        })));
    app.update();
    assert_eq!(
        app.world().get::<Rights>(link).unwrap().role,
        crate::roles::ADMIN
    );
}

/// A player saved flying comes back flying only if its rights let it
/// fly now (`mossholm.fly`, here a grant, in a world that allows cheats), at its role's quota;
/// otherwise it spawns with the default abilities, the fly bit not held. The row's flying mode
/// is never a grant.
#[test]
fn a_player_saved_flying_comes_back_flying_only_if_it_may_still_fly() {
    use crate::commands::ServerRights;
    use crate::roles::{DEFAULT_MAX_FLY_SPEED, FLY};
    use game_persistence::StoredCapability;

    let spawn_saved_flying = |cheats_allowed: bool, grants: StoredGrants| {
        let identity = IdentityKey::dev_client(1);
        let (mut app, manual, _) = joining_app(&identity);
        let mut server = ServerRights::builtin();
        server.cheats_allowed = cheats_allowed;
        app.insert_resource(server);
        app.update();
        manual
            .next()
            .unwrap()
            .answer(Ok(PlayerLookup::Found(StoredPlayer {
                items: Vec::new(),
                player: PlayerId::new(5).unwrap(),
                session: PlayerSession::FIRST,
                snapshot: PlayerSnapshot {
                    pos: SubBlockPos::new(0, 0, 0),
                    yaw: 0,
                    flying: true,
                    noclip: false,
                },
                grants,
                gauges: Vec::new(),
                statuses: Vec::new(),
                cooldowns: Vec::new(),
                mode: None,
            })));
        app.update();
        let world = app.world_mut();
        let mut players = world.query::<(&MoveAbilities, &MoveState)>();
        let found: Vec<(MoveAbilities, bool)> = players
            .iter(world)
            .map(|(abilities, state)| (*abilities, state.flying()))
            .collect();
        assert_eq!(found.len(), 1, "{found:?}");
        found[0]
    };
    let fly = || StoredGrants {
        role: None,
        capabilities: vec![StoredCapability {
            name: FLY.to_owned(),
            expires_ms: None,
        }],
    };
    assert_eq!(
        spawn_saved_flying(true, fly()),
        (
            MoveAbilities {
                fly: true,
                max_fly_speed: DEFAULT_MAX_FLY_SPEED,
                noclip: false,
                inert: false,
                aloft: false,
            },
            true
        )
    );
    assert_eq!(
        spawn_saved_flying(false, fly()),
        (MoveAbilities::default(), false),
        "a world without cheats: nobody flies"
    );
    assert_eq!(
        spawn_saved_flying(true, StoredGrants::default()),
        (MoveAbilities::default(), false),
        "no mossholm.fly"
    );
}

/// ADR 0086: a player saved flying by a status it still has comes back flying, without any right to; one
/// whose status is gone does not.
#[test]
fn a_player_saved_flying_by_a_status_comes_back_flying_with_it() {
    use game_content::harms::{HarmSource, load_harms};
    use game_content::pack::parse_manifest;
    use game_content::statuses::{StatusSource, load_statuses};
    use game_content::test_support::{
        GAME_DIR, GAME_HARM_FILES, GAME_MANIFEST, GAME_STATUS_FILES, shipped,
    };

    let loaded = shipped();
    let manifest = parse_manifest(GAME_MANIFEST).unwrap();
    let harms = HarmSource {
        dir: GAME_DIR,
        manifest: &manifest,
        files: &GAME_HARM_FILES,
    };
    let harms = load_harms(&[harms], &loaded).unwrap();
    let mut files = GAME_STATUS_FILES.to_vec();
    files.push(("winged.ron", "(allows: [fly])"));
    let statuses = StatusSource {
        dir: GAME_DIR,
        manifest: &manifest,
        files: &files,
    };
    let statuses = load_statuses(&[statuses], &loaded, &harms).unwrap();
    let comes_back = |status: Option<&str>| {
        let identity = IdentityKey::dev_client(1);
        let (mut app, manual, _) = joining_app(&identity);
        let names = GaugeNames(loaded.gauges.table());
        app.insert_resource(BodyRules::default().with_statuses(&statuses, &names));
        app.update();
        let statuses = status.map(|status| StoredStatus {
            status: status.to_owned(),
            times: 1,
            left: Some(100),
        });
        manual
            .next()
            .unwrap()
            .answer(Ok(PlayerLookup::Found(StoredPlayer {
                items: Vec::new(),
                player: PlayerId::new(5).unwrap(),
                session: PlayerSession::FIRST,
                snapshot: PlayerSnapshot {
                    pos: SubBlockPos::new(0, 0, 0),
                    yaw: 0,
                    flying: true,
                    noclip: true,
                },
                grants: StoredGrants::default(),
                gauges: Vec::new(),
                statuses: statuses.into_iter().collect(),
                cooldowns: Vec::new(),
                mode: None,
            })));
        app.update();
        let world = app.world_mut();
        let mut players = world.query::<(&MoveAbilities, &MoveState)>();
        let (abilities, state) = players.single(world).unwrap();
        assert!(!abilities.fly && !state.noclipping());
        state.flying()
    };
    assert!(comes_back(Some("mossholm_survival:winged")));
    assert!(!comes_back(None));
    assert!(!comes_back(Some("other:winged")), "of a pack that is gone");
}

/// ADR 0055: a player enters the world with the body players get, named in what is replicated.
#[test]
fn a_player_enters_with_the_players_body() {
    let mut tall = game_sim::BodyMotion::DEFAULT;
    tall.height *= 2;
    for bodies in [
        game_sim::Bodies::default(),
        game_sim::Bodies::with_players(tall),
    ] {
        let (mut app, manual, _) = joining_app(&IdentityKey::dev_client(1));
        let expected = bodies.players();
        app.insert_resource(bodies);
        app.update();
        manual
            .next()
            .unwrap()
            .answer(Ok(PlayerLookup::Found(StoredPlayer {
                items: Vec::new(),
                player: PlayerId::new(5).unwrap(),
                session: PlayerSession::FIRST,
                snapshot: PlayerSnapshot {
                    pos: SubBlockPos::new(0, 0, 0),
                    yaw: 0,
                    flying: false,
                    noclip: false,
                },
                grants: StoredGrants::default(),
                gauges: Vec::new(),
                statuses: Vec::new(),
                cooldowns: Vec::new(),
                mode: None,
            })));
        app.update();
        let world = app.world_mut();
        let states: Vec<_> = world.query::<&game_sim::BodyState>().iter(world).collect();
        assert_eq!(states, [&expected]);
    }
}

/// ADR 0031: a player saved noclipping comes back noclipping, without the
/// inside-blocks check, only if it may still fly and noclip (the grant is its rights', never
/// the row's); otherwise it is placed like anyone (`Placing`), noclip off, flying if it may.
#[test]
fn a_player_saved_noclipping_comes_back_noclipping_only_if_it_may_still() {
    use crate::commands::ServerRights;
    use crate::roles::{FLY, NOCLIP};
    use crate::session::Placing;
    use game_persistence::StoredCapability;
    use game_sim::PlayerInput;

    let spawn = |flying: bool, noclip: bool, grants: &[&str]| {
        let identity = IdentityKey::dev_client(1);
        let (mut app, manual, _) = joining_app(&identity);
        let mut server = ServerRights::builtin();
        server.cheats_allowed = true;
        app.insert_resource(server);
        app.update();
        manual
            .next()
            .unwrap()
            .answer(Ok(PlayerLookup::Found(StoredPlayer {
                items: Vec::new(),
                player: PlayerId::new(5).unwrap(),
                session: PlayerSession::FIRST,
                snapshot: PlayerSnapshot {
                    pos: SubBlockPos::new(0, 0, 0),
                    yaw: 0,
                    flying,
                    noclip,
                },
                grants: StoredGrants {
                    role: None,
                    capabilities: grants
                        .iter()
                        .map(|name| StoredCapability {
                            name: (*name).to_owned(),
                            expires_ms: None,
                        })
                        .collect(),
                },
                gauges: Vec::new(),
                statuses: Vec::new(),
                cooldowns: Vec::new(),
                mode: None,
            })));
        app.update();
        let world = app.world_mut();
        let mut players = world.query::<(&MoveState, Option<&Placing>, Option<&PlayerInput>)>();
        let found: Vec<_> = players
            .iter(world)
            .map(|(state, placing, input)| {
                (
                    state.flying(),
                    state.noclipping(),
                    placing.map(|placing| placing.noclip),
                    input.map_or(0, |input| input.0.modes),
                )
            })
            .collect();
        assert_eq!(found.len(), 1, "{found:?}");
        found[0]
    };
    // (flying, noclipping, placed: Some(noclip variant), the held input's modes)
    assert_eq!(
        spawn(true, true, &[FLY, NOCLIP]),
        (true, true, Some(true), MoveInput::NOCLIP),
        "both rights: noclipping, never lifted, the mode held until the client's inputs"
    );
    assert_eq!(
        spawn(true, true, &[FLY]),
        (true, false, Some(false), 0),
        "no mossholm.noclip"
    );
    assert_eq!(
        spawn(true, true, &[NOCLIP]),
        (false, false, Some(false), 0),
        "no mossholm.fly"
    );
    assert_eq!(
        spawn(true, true, &[]),
        (false, false, Some(false), 0),
        "neither"
    );
    assert_eq!(
        spawn(true, false, &[FLY, NOCLIP]),
        (true, false, Some(false), 0),
        "saved flying only: not noclipping"
    );
    assert_eq!(
        spawn(false, true, &[FLY, NOCLIP]),
        (false, false, Some(false), 0),
        "a row noclipping without flying (never written): placed like anyone"
    );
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
