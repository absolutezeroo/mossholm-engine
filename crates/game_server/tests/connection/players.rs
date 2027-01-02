//! Players: joins, loads, placement, saves and rejoins.

use bevy::prelude::*;
use game_persistence::{IdentityKey, RealmId};
use game_protocol::{MoveInput, PreGameToClient, RefusalReason};
use game_server::{DefaultRoleFlight, SessionPlayer, SpawnPoint};
use game_server::{MainState as _, RealmBlocks};
use game_sim::SimPos;
use game_voxel::{BlockPos, SubBlockPos};
use lightyear::prelude::client::Disconnect;

use crate::support::{
    Net, NetOptions, PreGame, TempDir, hold_buttons, leave, server_player, session_player, sessions,
};

fn stored_player(raw: u32, session: u32, feet: SubBlockPos) -> game_persistence::StoredPlayer {
    game_persistence::StoredPlayer {
        items: Vec::new(),
        player: game_protocol::PlayerId::new(raw).unwrap(),
        session: game_persistence::PlayerSession::new(session).unwrap(),
        snapshot: game_persistence::PlayerSnapshot {
            realm: RealmId::MAIN,
            pos: feet,
            yaw: 0,
            flying: false,
            noclip: false,
        },
        grants: game_persistence::StoredGrants::default(),
        gauges: Vec::new(),
        statuses: Vec::new(),
        cooldowns: Vec::new(),
        mode: None,
        way: Vec::new(),
        realms: Vec::new(),
    }
}

/// Why the server refused the client, as the client was told.
fn told(net: &Net) -> Option<RefusalReason> {
    let received = &net.client.world().resource::<PreGame>().received;
    received.iter().find_map(|message| match message {
        PreGameToClient::Refused(reason) => Some(*reason),
        _ => None,
    })
}

/// A join waits for its player's load while the ticks go on, then spawns the
/// saved player where it was, in its next session; the load asked for the link's identity.
#[test]
fn a_join_waits_for_its_load_then_spawns_the_saved_player_where_it_was() {
    let (mut net, manual) = Net::with_manual_player_loads(NetOptions::default());
    let start = *net.server.world().resource::<game_sim::Tick>();
    net.steps(30);
    assert!(
        net.server.world().resource::<game_sim::Tick>().0 > start.0 + 20,
        "the ticks go on"
    );
    assert!(
        session_player(&mut net).is_none(),
        "no player before the answer"
    );
    let load = manual.next().expect("the join asked for its player");
    assert_eq!(load.identity(), &IdentityKey::dev_client(1));
    assert!(manual.next().is_none(), "one load at a time");

    let spawn = net.server.world().main_state::<SpawnPoint>().unwrap().0;
    let saved = SubBlockPos::new(spawn.x + 3 * game_voxel::SUB_BLOCK_UNITS, spawn.y, spawn.z);
    load.answer(Ok(game_persistence::PlayerLookup::Found(stored_player(
        7, 3, saved,
    ))));
    net.step_until(|net| session_player(net).is_some());
    let (session, feet) = session_player(&mut net).unwrap();
    assert_eq!(session.player, game_protocol::PlayerId::new(7).unwrap());
    assert_eq!(session.session.get(), 4, "the next session");
    assert_eq!(feet.0.x, saved.x, "spawned where it was saved");
    assert_eq!(sessions(&net).online(), 1);
    net.own_player();
}

/// A first login (`Absent`) gets a new id and spawns at the spawn point in its
/// first session; a transient error is retried with a new load first.
#[test]
fn a_first_login_gets_a_new_player_and_a_transient_error_is_retried() {
    let (mut net, manual) = Net::with_manual_player_loads(NetOptions::default());
    net.step_until(|_| true);
    let load = loop {
        if let Some(load) = manual.next() {
            break load;
        }
        net.steps(1);
    };
    load.answer(Err(game_persistence::DbError::Busy { pending: 1 }));
    let retried = loop {
        if let Some(load) = manual.next() {
            break load;
        }
        assert!(session_player(&mut net).is_none());
        net.steps(1);
    };
    retried.answer(Ok(game_persistence::PlayerLookup::Absent));
    net.step_until(|net| session_player(net).is_some());
    let (session, _) = session_player(&mut net).unwrap();
    assert_eq!(session.player, game_protocol::PlayerId::FIRST);
    assert_eq!(session.session, game_persistence::PlayerSession::FIRST);
    assert_eq!(
        sessions(&net).player_of(&IdentityKey::dev_client(1)),
        Some(game_protocol::PlayerId::FIRST)
    );
}

/// A player whose rows cannot be read is refused, never replaced by a new
/// player at the spawn point (its next save would overwrite the real row), and its client is told
/// (it waited for ever).
#[test]
fn a_corrupt_player_is_refused_never_created_afresh() {
    let (mut net, manual) = Net::with_manual_player_loads(NetOptions::default());
    let load = loop {
        if let Some(load) = manual.next() {
            break load;
        }
        net.steps(1);
    };
    load.answer(Err(game_persistence::DbError::Corrupt {
        table: "player_state",
        detail: "a test".to_owned(),
    }));
    net.step_until(|net| sessions(net).refused() == 1);
    assert_eq!(
        sessions(&net).refused_for(game_server::JoinRefusal::Corrupt),
        1
    );
    net.step_until(|net| told(net) == Some(RefusalReason::PlayerUnavailable));
    net.steps(30);
    assert!(session_player(&mut net).is_none());
    assert!(manual.next().is_none(), "never loaded again");
    assert_eq!(sessions(&net).player_of(&IdentityKey::dev_client(1)), None);
}

/// Past `player_load_timeout_ms` the login is refused and its client told; an
/// answer coming later spawns nothing.
#[test]
fn a_join_past_its_timeout_is_refused_and_a_late_answer_spawns_nothing() {
    let (mut net, manual) = Net::with_manual_player_loads(NetOptions {
        join: game_server::JoinLimits {
            load_timeout_ticks: 10,
            ..game_server::JoinLimits::default()
        },
        ..NetOptions::default()
    });
    let load = loop {
        if let Some(load) = manual.next() {
            break load;
        }
        net.steps(1);
    };
    net.step_until(|net| sessions(net).refused() == 1);
    assert_eq!(
        sessions(&net).refused_for(game_server::JoinRefusal::Timeout),
        1
    );
    net.step_until(|net| told(net) == Some(RefusalReason::PlayerLoadTimeout));
    assert!(load.given_up(), "the refused join dropped its load");
    load.answer(Ok(game_persistence::PlayerLookup::Absent));
    net.steps(30);
    assert!(session_player(&mut net).is_none());
}

/// A link that leaves during its join gives its load up (a reader would skip
/// it) and frees its identity; nothing is spawned.
#[test]
fn a_link_that_leaves_during_its_join_gives_its_load_up() {
    let (mut net, manual) = Net::with_manual_player_loads(NetOptions::default());
    let load = loop {
        if let Some(load) = manual.next() {
            break load;
        }
        net.steps(1);
    };
    let entity = net.client_entity;
    net.client.world_mut().trigger(Disconnect { entity });
    net.step_until(|net| net.server.world().get_entity(net.link).is_err());
    assert!(load.given_up());
    load.answer(Ok(game_persistence::PlayerLookup::Absent));
    net.steps(10);
    assert!(session_player(&mut net).is_none());
    assert_eq!(sessions(&net).online(), 0);
}

/// End to end on a real world database: a player saved before (here written by
/// hand at session 1) rejoins in session 2 with the same id where it was, and once the
/// writer confirms the join, a load reads session 2.
#[test]
fn a_saved_player_rejoins_from_the_world_database() {
    use game_persistence::{
        DbSettings, NewPlayer, PlayerLookup, PlayerSnapshot, Request, TickBatch, WorldDb,
    };

    let temp = TempDir::new("rejoin");
    let mut db = WorldDb::open(&temp.path().join("world.sqlite"), DbSettings::default()).unwrap();
    let player = db.info.next_player.unwrap();
    let feet = SubBlockPos::new(5 * game_voxel::SUB_BLOCK_UNITS, 40 << 12, 0);
    db.client
        .call_blocking(Request::CommitTick(TickBatch {
            new_players: vec![NewPlayer {
                player,
                identity: IdentityKey::dev_client(1),
                snapshot: PlayerSnapshot {
                    realm: RealmId::MAIN,
                    pos: feet,
                    yaw: 0,
                    flying: false,
                    noclip: false,
                },
            }],
            ..Default::default()
        }))
        .unwrap();
    // The allocator's floor was read before the hand-written player: no new player is
    // created here (the load finds it), so no id is allocated.
    let loads = db.player_loads.clone();
    let (mut net, writer) = Net::with_database(db, NetOptions::default());
    net.step_until(|net| session_player(net).is_some());
    let (session, pos) = session_player(&mut net).unwrap();
    assert_eq!(session.player, player);
    assert_eq!(session.session.get(), 2);
    assert_eq!(pos.0.x, feet.x);
    net.step_until(|net| {
        !net.server
            .world()
            .resource::<game_server::ChunkSaves>()
            .is_player_unconfirmed(player)
    });
    let found = loads.load_blocking(IdentityKey::dev_client(1));
    assert!(
        matches!(&found, Ok(PlayerLookup::Found(stored)) if stored.session.get() == 2),
        "{found:?}"
    );
    drop(net);
    writer.shutdown().unwrap();
}

/// Review of S4c-5c (failed before: the integrated server's `the_integrated_server_grants_the_
/// requested_view_distance` timed out): the client asks for its view distance once, when
/// connected, usually while its join still loads; the request is kept and answered once the
/// player spawns.
#[test]
fn a_view_distance_asked_during_the_join_is_answered_at_spawn() {
    let (mut net, manual) = Net::with_manual_player_loads(NetOptions::default());
    let load = loop {
        if let Some(load) = manual.next() {
            break load;
        }
        net.steps(1);
    };
    net.view(&[6]);
    net.steps(10);
    assert!(net.view_answers().is_empty(), "no player yet");
    load.answer(Ok(game_persistence::PlayerLookup::Absent));
    net.step_until(|net| !net.view_answers().is_empty());
    assert_eq!(net.view_answers(), [6]);
}

/// Answers the join's player load of `net` with player 7, saved at `feet` in session 1.
fn rejoin_saved_at(net: &mut Net, manual: &game_persistence::ManualPlayerLoads, feet: SubBlockPos) {
    rejoin_as(net, manual, stored_player(7, 1, feet));
}

/// Answers the join's player load of `net` with `stored`.
fn rejoin_as(
    net: &mut Net,
    manual: &game_persistence::ManualPlayerLoads,
    stored: game_persistence::StoredPlayer,
) {
    let load = loop {
        if let Some(load) = manual.next() {
            break load;
        }
        net.steps(1);
    };
    load.answer(Ok(game_persistence::PlayerLookup::Found(stored)));
    net.step_until(|net| session_player(net).is_some());
}

/// Whether the server's player still waits for its placement.
fn placing(net: &mut Net) -> bool {
    let world = net.server.world_mut();
    world
        .query_filtered::<(), With<game_server::Placing>>()
        .iter(world)
        .next()
        .is_some()
}

/// A player saved where blocks stand now (here three blocks under the spawn
/// point's surface, in the loaded spawn area) is lifted out, onto the surface, before any
/// simulation step: never stuck inside the ground.
#[test]
fn a_returning_player_inside_blocks_is_lifted_out() {
    let (mut net, manual) = Net::with_manual_player_loads(NetOptions::default());
    let spawn = net.server.world().main_state::<SpawnPoint>().unwrap().0;
    let buried = SubBlockPos::new(spawn.x, spawn.y - 3 * game_voxel::SUB_BLOCK_UNITS, spawn.z);
    rejoin_saved_at(&mut net, &manual, buried);
    let (_, feet) = session_player(&mut net).unwrap();
    assert!(!placing(&mut net), "placed in the tick it spawned");
    assert_eq!(feet.0, spawn, "lifted onto the surface");
}

/// Where a player was in a realm that is not open says nothing of the main one (ADR 0109): it comes back at the
/// spawn point, never at the same coordinates.
#[test]
fn a_player_of_a_realm_that_is_not_open_comes_back_at_the_spawn_point() {
    let (mut net, manual) = Net::with_manual_player_loads(NetOptions::default());
    let spawn = net.server.world().main_state::<SpawnPoint>().unwrap().0;
    let beside = SubBlockPos::new(spawn.x + 5 * game_voxel::SUB_BLOCK_UNITS, spawn.y, spawn.z);
    let mut stored = stored_player(7, 1, beside);
    stored.snapshot.realm = RealmId::new(1).unwrap();
    rejoin_as(&mut net, &manual, stored);
    let (_, feet) = session_player(&mut net).unwrap();
    assert_eq!((feet.0.x, feet.0.z), (spawn.x, spawn.z));
}

/// Twenty blocks (more than a returning player may be lifted) built over the spawn point;
/// returns the place on top of them.
fn build_over_the_spawn_point(net: &mut Net) -> SubBlockPos {
    let spawn = net.server.world().main_state::<SpawnPoint>().unwrap().0;
    let ground = spawn.block();
    let mut world = net
        .server
        .world_mut()
        .main_state_mut::<RealmBlocks>()
        .unwrap();
    let block = world
        .block(BlockPos::new(ground.x, ground.y - 1, ground.z))
        .unwrap();
    for rise in 0..20 {
        world.set_block(BlockPos::new(ground.x, ground.y + rise, ground.z), block);
    }
    SubBlockPos::new(spawn.x, spawn.y + 20 * game_voxel::SUB_BLOCK_UNITS, spawn.z)
}

/// The spawn point is the generated ground, whatever was built there since: a new player stands
/// on the build from its first tick, never inside it.
#[test]
fn a_new_player_stands_on_what_was_built_over_the_spawn_point() {
    let (mut net, manual) = Net::with_manual_player_loads(NetOptions::default());
    let top = build_over_the_spawn_point(&mut net);
    let load = loop {
        if let Some(load) = manual.next() {
            break load;
        }
        net.steps(1);
    };
    load.answer(Ok(game_persistence::PlayerLookup::Absent));
    net.step_until(|net| session_player(net).is_some());
    assert_eq!(session_player(&mut net).unwrap().1.0, top);
    assert!(!placing(&mut net));
}

/// A position saved outside the world (the bounds changed, or a bad row) goes
/// to the spawn point, never placed.
#[test]
fn a_returning_player_saved_outside_the_world_goes_to_the_spawn_point() {
    let (mut net, manual) = Net::with_manual_player_loads(NetOptions::default());
    let spawn = net.server.world().main_state::<SpawnPoint>().unwrap().0;
    let outside = SubBlockPos::new(spawn.x, game_voxel::WORLD_MAX_Y << 12, spawn.z);
    rejoin_saved_at(&mut net, &manual, outside);
    let (_, feet) = session_player(&mut net).unwrap();
    assert_eq!(feet.0, spawn);
    assert!(!placing(&mut net));
}

/// A player saved far from anything loaded stays exactly where it was saved
/// (the simulation freezes it next to unloaded chunks) until its chunks arrive and it is
/// placed: it never falls through terrain that is not there yet.
#[test]
fn a_returning_player_waits_unmoved_until_its_chunks_are_loaded() {
    let (mut net, manual) = Net::with_manual_player_loads(NetOptions::default());
    let spawn = net.server.world().main_state::<SpawnPoint>().unwrap().0;
    let far = SubBlockPos::new(
        spawn.x + 12 * 32 * game_voxel::SUB_BLOCK_UNITS,
        spawn.y + 40 * game_voxel::SUB_BLOCK_UNITS,
        spawn.z,
    );
    rejoin_saved_at(&mut net, &manual, far);
    assert!(placing(&mut net), "its chunks are not loaded yet");
    net.step_until(|net| {
        let unmoved = session_player(net).is_some_and(|(_, feet)| feet.0 == far);
        assert!(!placing(net) || unmoved, "moved before it was placed");
        !placing(net)
    });
}

/// A player buried deeper than it may be lifted (here `player_max_rise_
/// blocks` 0) goes to the spawn point, unmoving there: never left inside blocks.
#[test]
fn a_returning_player_stuck_in_blocks_goes_to_the_spawn_point() {
    let (mut net, manual) = Net::with_manual_player_loads(NetOptions {
        join: game_server::JoinLimits {
            max_rise_blocks: 0,
            ..game_server::JoinLimits::default()
        },
        ..NetOptions::default()
    });
    let spawn = net.server.world().main_state::<SpawnPoint>().unwrap().0;
    let buried = SubBlockPos::new(spawn.x, spawn.y - 3 * game_voxel::SUB_BLOCK_UNITS, spawn.z);
    rejoin_saved_at(&mut net, &manual, buried);
    let (_, feet) = session_player(&mut net).unwrap();
    assert!(!placing(&mut net));
    assert_eq!(feet.0, spawn);
}

/// End to end on a real world database: a player that moved and left is saved
/// where it left, and once the writer confirms the leave save, a load reads that position
/// (the `Remove` observer reads the player's components during lightyear's despawn).
#[test]
fn a_player_that_left_is_saved_where_it_left() {
    use game_persistence::{DbSettings, PlayerLookup, WorldDb};
    use game_server::ChunkSaves;

    let temp = TempDir::new("leave-save");
    let db = WorldDb::open(&temp.path().join("world.sqlite"), DbSettings::default()).unwrap();
    let loads = db.player_loads.clone();
    // No interval save during the test: only the leave save can write the position.
    let options = NetOptions {
        join: game_server::JoinLimits {
            save_interval_ticks: 18_000,
            ..game_server::JoinLimits::default()
        },
        ..NetOptions::default()
    };
    let (mut net, writer) = Net::with_database(db, options);
    net.step_until(|net| session_player(net).is_some());
    let (session, _) = session_player(&mut net).unwrap();
    let unconfirmed = |net: &Net| {
        net.server
            .world()
            .resource::<ChunkSaves>()
            .is_player_unconfirmed(session.player)
    };
    net.step_until(|net| !unconfirmed(net));

    let left_at = move_and_settle(&mut net, 2);
    leave(&mut net);
    net.step_until(|net| !unconfirmed(net));
    let found = loads.load_blocking(IdentityKey::dev_client(1));
    assert!(
        matches!(&found, Ok(PlayerLookup::Found(stored)) if stored.snapshot.pos == left_at),
        "{found:?}, left at {left_at:?}"
    );
    drop(net);
    writer.shutdown().unwrap();
}

/// A player saved flying keeps flying on the server at every tick from its
/// spawn, through its client's first input message (which reset the input to the default
/// before `game_net::held_input` prefilled lightyear's buffer: the player fell for the ticks
/// the client runs ahead), its client holding the fly bit as its seeded toggle does.
#[test]
fn a_player_restored_flying_never_stops_flying_on_the_server() {
    let (mut net, manual) = Net::with_manual_player_loads(NetOptions {
        flight: DefaultRoleFlight {
            fly: true,
            max_fly_speed: 0,
        },
        allow_cheats: true,
        ..NetOptions::default()
    });
    hold_buttons(&mut net, MoveInput::FLY);
    let spawn = net.server.world().main_state::<SpawnPoint>().unwrap().0;
    let aloft = SubBlockPos::new(spawn.x, spawn.y + 8 * game_voxel::SUB_BLOCK_UNITS, spawn.z);
    let load = loop {
        if let Some(load) = manual.next() {
            break load;
        }
        net.steps(1);
    };
    let mut saved = stored_player(7, 1, aloft);
    saved.snapshot.flying = true;
    load.answer(Ok(game_persistence::PlayerLookup::Found(saved)));
    net.step_until(|net| session_player(net).is_some());
    for step in 0..60 {
        let (pos, state, _) = server_player(&mut net);
        assert!(state.flying(), "step {step}: not flying on the server");
        assert!(
            pos.0.y >= aloft.y - game_voxel::SUB_BLOCK_UNITS / 64,
            "step {step}: fell to {pos:?}"
        );
        net.steps(1);
    }
}

/// Server: drops the client's player `blocks` east of the spawn point and steps until it
/// rests on the ground; returns its feet there (never the spawn point).
fn move_and_settle(net: &mut Net, blocks: i32) -> SubBlockPos {
    let spawn = net.server.world().main_state::<SpawnPoint>().unwrap().0;
    net.teleport(SubBlockPos::new(
        spawn.x + blocks * game_voxel::SUB_BLOCK_UNITS,
        spawn.y + game_voxel::SUB_BLOCK_UNITS,
        spawn.z,
    ));
    let mut rest = None;
    net.step_until(|net| {
        let (_, state, _) = server_player(net);
        let (_, feet) = session_player(net).unwrap();
        let settled = state.on_ground && rest == Some(feet.0);
        rest = Some(feet.0);
        settled
    });
    let rest = rest.unwrap();
    assert_ne!(rest, spawn);
    rest
}

/// Three runs of the server on one world database. The first identity moves and
/// leaves; a second identity gets a player of its own (a second row); the first comes back,
/// after a restart, exactly where it left, in its next session.
#[test]
fn players_come_back_where_they_left_across_restarts() {
    use game_persistence::{DbSettings, PlayerLookup, WorldDb};
    use game_server::ChunkSaves;

    let temp = TempDir::new("player-restarts");
    let path = temp.path().join("world.sqlite");
    // Runs a server on the file with the client `client_id`, does `play` once its player is
    // confirmed, lets it leave, waits for its saves and closes the database.
    let run = |client_id: u64, play: &mut dyn FnMut(&mut Net, SessionPlayer, SimPos)| {
        let db = WorldDb::open(&path, DbSettings::default()).unwrap();
        let options = NetOptions {
            client_id,
            ..NetOptions::default()
        };
        let (mut net, writer) = Net::with_database(db, options);
        net.step_until(|net| session_player(net).is_some());
        let (session, feet) = session_player(&mut net).unwrap();
        let unconfirmed = |net: &Net| {
            net.server
                .world()
                .resource::<ChunkSaves>()
                .is_player_unconfirmed(session.player)
        };
        net.step_until(|net| !unconfirmed(net));
        play(&mut net, session, feet);
        leave(&mut net);
        net.step_until(|net| !unconfirmed(net));
        drop(net);
        writer.shutdown().unwrap();
    };

    let mut first = None;
    let mut left_at = None;
    run(1, &mut |net, session, _| {
        assert_eq!(session.session.get(), 1, "a new player");
        first = Some(session.player);
        left_at = Some(move_and_settle(net, 3));
    });
    let (first, left_at) = (first.unwrap(), left_at.unwrap());

    let mut second = None;
    run(2, &mut |_, session, _| {
        assert_eq!(session.session.get(), 1, "a new player");
        second = Some(session.player);
    });
    assert_ne!(second, Some(first), "two identities, two players");

    run(1, &mut |_, session, feet| {
        assert_eq!(session.player, first);
        assert_eq!(session.session.get(), 2, "the next session");
        assert_eq!(feet.0, left_at, "where it left");
    });

    let db = WorldDb::open(&path, DbSettings::default()).unwrap();
    for (client, player) in [(1, Some(first)), (2, second)] {
        let found = db
            .player_loads
            .load_blocking(IdentityKey::dev_client(client));
        assert!(
            matches!(&found, Ok(PlayerLookup::Found(stored)) if Some(stored.player) == player),
            "{found:?}"
        );
    }
    db.writer.shutdown().unwrap();
}
