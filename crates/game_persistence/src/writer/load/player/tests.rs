//! Player loads through a real writer thread and file: absent, found and corrupt answers, one
//! snapshot per load, a load served while a write waits for a lock, a given-up load skipped,
//! polling without waiting, and a closed database.

use std::num::{NonZeroU8, NonZeroU16, NonZeroU32};
use std::time::{Duration, Instant};

use game_protocol::PlayerId;
use game_voxel::SubBlockPos;
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions, Connection};

use super::{PendingPlayerLoad, PlayerLoadAnswer, PlayerLookup, StoredPlayer, load_player_with};
use crate::database::reader_options;
use crate::test_support::{
    TempDir, block_on, commit, hold_write_lock, next_reply, open, open_world, release_write_lock,
};
use crate::writer::load::LoadRequest;
use crate::{
    CooldownSave, DbError, DbSettings, GaugeSave, IdentityKey, ItemOp, ItemOwner, ItemSlot,
    ModeSave, NamedRealm, NewPlayer, PlayerJoin, PlayerLoads, PlayerSave, PlayerSession,
    PlayerSnapshot, RealmId, Request, Stack, StatusSave, StoredCooldown, StoredGauge, StoredGrants,
    StoredMode, StoredStack, StoredStatus, TickBatch, TryLoadError, WayPlace, WaySave, WorldDb,
};

fn id(raw: u32) -> PlayerId {
    PlayerId::new(raw).unwrap()
}

fn at(x: i32, flying: bool) -> PlayerSnapshot {
    PlayerSnapshot {
        realm: RealmId::MAIN,
        pos: SubBlockPos::new(x, 64 << 12, -x),
        yaw: 4_096,
        flying,
        noclip: false,
    }
}

/// A tick creating player `raw` for dev client `client`, at `x`.
fn creating(raw: u32, client: u64, x: i32) -> TickBatch {
    TickBatch {
        new_players: vec![NewPlayer {
            player: id(raw),
            identity: IdentityKey::dev_client(client),
            snapshot: at(x, false),
        }],
        ..Default::default()
    }
}

/// A tick joining player `raw` (session `from` in the database) and saving it at `x`, flying.
fn joining(raw: u32, from: PlayerSession, x: i32) -> TickBatch {
    let join = PlayerJoin::new(id(raw), from).unwrap();
    TickBatch {
        joins: vec![join],
        player_saves: vec![PlayerSave {
            player: id(raw),
            session: join.to(),
            snapshot: at(x, true),
        }],
        ..Default::default()
    }
}

/// Starts a load of `identity` and polls it (real time, bounded) until it answers.
fn load(loads: &PlayerLoads, identity: IdentityKey) -> PlayerLoadAnswer {
    let mut pending = loads.try_load(identity).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        pending = match pending.try_answer() {
            Ok(answer) => return answer,
            Err(pending) => pending,
        };
        assert!(Instant::now() < deadline, "no player load answer");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn absent(answer: PlayerLoadAnswer) -> bool {
    matches!(answer, Ok(PlayerLookup::Absent))
}

fn found(answer: PlayerLoadAnswer) -> StoredPlayer {
    match answer {
        Ok(PlayerLookup::Found(stored)) => stored,
        other => panic!("not found: {other:?}"),
    }
}

/// Runs `sql` on a connection of its own (rows no build writes).
fn execute(temp: &TempDir, sql: &'static str) {
    block_on(async {
        let mut connection = SqliteConnectOptions::new()
            .filename(temp.db())
            .connect()
            .await
            .unwrap();
        sqlx::query(sql).execute(&mut connection).await.unwrap();
        connection.close().await.unwrap();
    });
}

#[test]
fn a_player_load_answers_absent_found_or_corrupt() {
    let temp = TempDir::new("player-load-answers");
    let WorldDb {
        mut client,
        player_loads,
        writer,
        ..
    } = open_world(&temp, DbSettings::default());
    let dev = IdentityKey::dev_client;
    assert!(absent(load(&player_loads, dev(7))));

    client
        .call_blocking(Request::CommitTick(creating(1, 7, 10)))
        .unwrap();
    let created = StoredPlayer {
        player: id(1),
        session: PlayerSession::FIRST,
        snapshot: at(10, false),
        grants: StoredGrants::default(),
        items: Vec::new(),
        gauges: Vec::new(),
        statuses: Vec::new(),
        cooldowns: Vec::new(),
        mode: None,
        way: Vec::new(),
        realms: Vec::new(),
    };
    assert_eq!(found(load(&player_loads, dev(7))), created);
    // Another identity is another player, or nobody.
    assert!(absent(load(&player_loads, dev(8))));
    assert!(absent(load(&player_loads, IdentityKey::local_host())));

    // A join then a save: the load gives the new session and the saved state.
    client
        .call_blocking(Request::CommitTick(joining(1, PlayerSession::FIRST, 20)))
        .unwrap();
    let joined = found(load(&player_loads, dev(7)));
    assert_eq!(joined.session, PlayerSession::new(2).unwrap());
    assert_eq!(joined.snapshot, at(20, true));

    // An identity without its state row: corrupt, never "absent" (a fresh spawn's next save
    // would overwrite the real player).
    execute(&temp, "INSERT INTO player (id, created_ms) VALUES (9, 0)");
    execute(
        &temp,
        "INSERT INTO player_identity (provider, subject, player, created_ms) \
         VALUES ('dev_client', x'0000000000000009', 9, 0)",
    );
    assert!(matches!(
        load(&player_loads, dev(9)),
        Err(DbError::Corrupt {
            table: "player_state",
            ..
        })
    ));
    // In another realm: its place is told with it.
    execute(&temp, "UPDATE player_state SET realm = 1 WHERE player = 1");
    let Ok(PlayerLookup::Found(elsewhere)) = load(&player_loads, dev(7)) else {
        panic!("a player in another realm is found");
    };
    assert_eq!(
        elsewhere.snapshot,
        PlayerSnapshot {
            realm: RealmId::new(1).unwrap(),
            ..at(20, true)
        }
    );
    execute(&temp, "UPDATE player_state SET realm = 0 WHERE player = 1");
    // A session the column accepts but no `u32` holds: corrupt too.
    execute(
        &temp,
        "UPDATE player_state SET session = 8589934592 WHERE player = 1",
    );
    assert!(matches!(
        load(&player_loads, dev(7)),
        Err(DbError::Corrupt {
            table: "player_state",
            ..
        })
    ));
    writer.shutdown().unwrap();
}

/// A join committed between the load's two statements does not reach it: the identity and
/// the state come from one snapshot (without the read transaction, the load returned the
/// joined state).
#[test]
fn a_join_committed_during_a_load_does_not_reach_it() {
    let temp = TempDir::new("player-load-snapshot");
    let settings = DbSettings::default();
    block_on(async {
        let db = open(&temp).await;
        commit(&db, creating(1, 7, 10)).await;
        let mut reader = reader_options(&temp.db(), &settings)
            .connect()
            .await
            .unwrap();
        let identity = IdentityKey::dev_client(7);
        let loaded = load_player_with(&mut reader, &identity, async || {
            commit(&db, joining(1, PlayerSession::FIRST, 20)).await;
        })
        .await;
        assert_eq!(
            found(loaded),
            StoredPlayer {
                player: id(1),
                session: PlayerSession::FIRST,
                snapshot: at(10, false),
                grants: StoredGrants::default(),
                items: Vec::new(),
                gauges: Vec::new(),
                statuses: Vec::new(),
                cooldowns: Vec::new(),
                mode: None,
                way: Vec::new(),
                realms: Vec::new(),
            }
        );
        // The next load sees the join.
        let next = found(load_player_with(&mut reader, &identity, async || {}).await);
        assert_eq!(next.session, PlayerSession::new(2).unwrap());
        assert_eq!(next.snapshot, at(20, true));
        reader.close().await.unwrap();
        db.close().await.unwrap();
    });
}

#[test]
fn a_player_load_is_served_while_a_write_waits_for_the_lock() {
    let temp = TempDir::new("player-load-beside-write");
    let settings = DbSettings {
        busy_timeout: Duration::from_secs(20),
        ..DbSettings::default()
    };
    let WorldDb {
        mut client,
        player_loads,
        writer,
        ..
    } = open_world(&temp, settings);
    client
        .call_blocking(Request::CommitTick(creating(1, 7, 10)))
        .unwrap();

    let blocker = block_on(hold_write_lock(&temp));
    // The writer now waits for the lock on this join...
    let write = client
        .try_send(Request::CommitTick(joining(1, PlayerSession::FIRST, 20)))
        .unwrap();
    // ...and the load still answers, with the state before the join.
    let loaded = found(load(&player_loads, IdentityKey::dev_client(7)));
    assert_eq!(loaded.session, PlayerSession::FIRST);
    assert!(
        client.try_recv().unwrap().is_none(),
        "the write was not stalled"
    );

    block_on(release_write_lock(blocker));
    let reply = next_reply(&mut client);
    assert_eq!(reply.id, write);
    assert!(reply.result.is_ok(), "{:?}", reply.result);
    writer.shutdown().unwrap();
}

/// A player load given up before a reader took it is skipped: with one reader, 100,000
/// given-up loads cost far less than as many reads, as this machine makes them (60 to 100 µs
/// each), while skipping them is channel traffic. Each is given up before it is queued, so no
/// reader can take it first.
#[test]
fn an_abandoned_player_load_is_skipped_unread() {
    let temp = TempDir::new("player-load-abandoned");
    let settings = DbSettings {
        read_connections: 1,
        ..DbSettings::default()
    };
    let WorldDb {
        player_loads,
        writer,
        ..
    } = open_world(&temp, settings);
    let started = Instant::now();
    for client in 0..1_000 {
        assert!(absent(
            player_loads.load_blocking(IdentityKey::dev_client(client))
        ));
    }
    let reads = started.elapsed() * 100;
    let started = Instant::now();
    for client in 0..100_000 {
        let (reply, answer) = async_channel::bounded(1);
        drop(answer);
        player_loads
            .requests
            .send_blocking(LoadRequest::Player {
                identity: IdentityKey::dev_client(client),
                reply,
            })
            .unwrap();
    }
    // Waits for its place: right after the last of them the queue may still be full, which
    // `try_load` rightly refuses.
    let next = player_loads.load_blocking(IdentityKey::dev_client(1));
    assert!(absent(next));
    let skipped = started.elapsed();
    assert!(skipped < reads / 2, "{skipped:?}, {reads:?} if read");
    writer.shutdown().unwrap();
}

/// A load queued before the shutdown is answered (the readers serve what is queued); after
/// it, a load cannot start.
#[test]
fn a_closed_database_refuses_player_loads() {
    let temp = TempDir::new("player-load-closed");
    let settings = DbSettings {
        read_connections: 1,
        ..DbSettings::default()
    };
    let WorldDb {
        player_loads,
        writer,
        ..
    } = open_world(&temp, settings);
    // Queued before the shutdown, which serves the loads already queued.
    let pending: PendingPlayerLoad = player_loads.try_load(IdentityKey::local_host()).unwrap();
    writer.shutdown().unwrap();
    // The readers served it before they stopped: answered, never left pending.
    assert!(matches!(pending.try_answer(), Ok(Ok(PlayerLookup::Absent))));
    assert_eq!(
        player_loads.try_load(IdentityKey::local_host()).err(),
        Some(TryLoadError::Closed)
    );
    assert!(matches!(
        player_loads.load_blocking(IdentityKey::local_host()),
        Err(DbError::Closed)
    ));
}

/// A pending load answers once its answer came, is given back while it has not, and answers
/// `Closed` when its request was dropped unanswered (the database stopped).
#[test]
fn a_pending_load_is_given_back_until_it_answers() {
    let (reply, answer) = async_channel::bounded::<PlayerLoadAnswer>(1);
    let pending = PendingPlayerLoad { answer };
    let pending = pending.try_answer().expect_err("nothing answered yet");
    reply.try_send(Ok(PlayerLookup::Absent)).unwrap();
    assert!(absent(pending.try_answer().unwrap()));

    let (reply, answer) = async_channel::bounded::<PlayerLoadAnswer>(1);
    drop(reply);
    let dropped = PendingPlayerLoad { answer };
    assert!(matches!(dropped.try_answer(), Ok(Err(DbError::Closed))));
}

/// A player's role and grants come with it, read in the same transaction as its
/// identity: a change committed between the reads is not seen, the next load sees it.
#[test]
fn grants_are_loaded_with_the_player_in_one_transaction() {
    use crate::{PermissionActor, PermissionChange, StoredCapability};
    let temp = TempDir::new("load-player-grants");
    block_on(async {
        let db = open(&temp).await;
        commit(&db, creating(1, 7, 10)).await;
        let change = |permissions| TickBatch {
            permissions,
            ..TickBatch::default()
        };
        commit(
            &db,
            change(vec![PermissionChange::Grant {
                actor: PermissionActor::Console,
                target: id(1),
                capability: "mossholm.fly".to_owned(),
                expires_ms: Some(9),
            }]),
        )
        .await;
        let mut reader = reader_options(&temp.db(), &DbSettings::default())
            .connect()
            .await
            .unwrap();
        let identity = IdentityKey::dev_client(7);
        let loaded = load_player_with(&mut reader, &identity, async || {
            commit(
                &db,
                change(vec![PermissionChange::SetRole {
                    actor: PermissionActor::Console,
                    target: id(1),
                    role: "admin".to_owned(),
                }]),
            )
            .await;
        })
        .await;
        let fly = StoredCapability {
            name: "mossholm.fly".to_owned(),
            expires_ms: Some(9),
        };
        assert_eq!(
            found(loaded).grants,
            StoredGrants {
                role: None,
                capabilities: vec![fly.clone()],
            }
        );
        let next = found(load_player_with(&mut reader, &identity, async || {}).await);
        assert_eq!(
            next.grants,
            StoredGrants {
                role: Some("admin".to_owned()),
                capabilities: vec![fly],
            }
        );
        reader.close().await.unwrap();
        db.close().await.unwrap();
    });
}

/// Review of D5-5b2: a player holding more grants than `MAX_GRANTS` (a database edited by
/// hand) is refused as corrupt, never allocated whole.
#[test]
fn a_player_with_too_many_grants_is_corrupt() {
    use crate::{MAX_GRANTS, PermissionActor, PermissionChange};
    let temp = TempDir::new("load-player-grants-bound");
    block_on(async {
        let db = open(&temp).await;
        commit(&db, creating(1, 7, 10)).await;
        let grants = (0..=MAX_GRANTS)
            .map(|i| PermissionChange::Grant {
                actor: PermissionActor::Console,
                target: id(1),
                capability: format!("mod.cap_{i}"),
                expires_ms: None,
            })
            .collect();
        commit(
            &db,
            TickBatch {
                permissions: grants,
                ..TickBatch::default()
            },
        )
        .await;
        let mut reader = reader_options(&temp.db(), &DbSettings::default())
            .connect()
            .await
            .unwrap();
        let loaded = load_player_with(&mut reader, &IdentityKey::dev_client(7), async || {}).await;
        assert!(matches!(loaded, Err(DbError::Corrupt { .. })), "{loaded:?}");
        reader.close().await.unwrap();
        db.close().await.unwrap();
    });
}

#[test]
fn a_players_stacks_come_with_it_in_slot_order() {
    let temp = TempDir::new("player-load-items");
    let WorldDb {
        mut client,
        player_loads,
        writer,
        ..
    } = open_world(&temp, DbSettings::default());
    client
        .call_blocking(Request::CommitTick(creating(1, 7, 10)))
        .unwrap();
    let first = client
        .reserve_item_ids_blocking(NonZeroU32::new(4).unwrap())
        .unwrap();
    let second = first.next().unwrap();
    let create = |item, slot, quantity, name: &str| ItemOp::Create {
        stack: Stack {
            item,
            at: ItemSlot {
                owner: ItemOwner::Player(id(1)),
                slot,
            },
            quantity: NonZeroU16::new(quantity).unwrap(),
        },
        name: name.to_owned(),
    };
    let batch = TickBatch {
        items: vec![
            create(first, 9, 3, "ns:late"),
            create(second, 2, 1, "ns:early"),
            ItemOp::Wear {
                from: Stack {
                    item: second,
                    at: ItemSlot {
                        owner: ItemOwner::Player(id(1)),
                        slot: 2,
                    },
                    quantity: NonZeroU16::MIN,
                },
                wear: 0,
                by: NonZeroU16::MIN,
            },
        ],
        ..Default::default()
    };
    client.call_blocking(Request::CommitTick(batch)).unwrap();
    let stored = |item, slot, quantity, name: &str| StoredStack {
        item,
        name: name.to_owned(),
        quantity: NonZeroU16::new(quantity).unwrap(),
        slot,
        wear: 0,
        data: None,
        inside: Vec::new(),
    };
    assert_eq!(
        found(load(&player_loads, IdentityKey::dev_client(7))).items,
        [
            StoredStack {
                wear: 1,
                ..stored(second, 2, 1, "ns:early")
            },
            stored(first, 9, 3, "ns:late")
        ]
    );
    drop((client, player_loads));
    writer.shutdown().unwrap();

    // What no build writes refuses the load: the player is never taken for one with nothing.
    for spoil in [
        "UPDATE item SET type_name = 'Not A Name' WHERE slot = 9",
        "UPDATE item SET type_name = 'ns:late', slot = -1 WHERE slot = 9",
    ] {
        execute(&temp, spoil);
        let WorldDb {
            client,
            player_loads,
            writer,
            ..
        } = open_world(&temp, DbSettings::default());
        let answer = load(&player_loads, IdentityKey::dev_client(7));
        assert!(
            matches!(answer, Err(DbError::Corrupt { table: "item", .. })),
            "{spoil}: {answer:?}"
        );
        drop((client, player_loads));
        writer.shutdown().unwrap();
    }
}

/// A player comes back with what it had of its gauges, its statuses, and what it waits for.
#[test]
fn a_player_is_loaded_with_its_gauges_its_statuses_and_its_cooldowns() {
    let temp = TempDir::new("player-load-gauges");
    let WorldDb {
        mut client,
        player_loads,
        writer,
        ..
    } = open_world(&temp, DbSettings::default());
    let held: Vec<StoredGauge> = [("a:breath", 15_000), ("a:life", 7_500)]
        .map(|(gauge, value)| StoredGauge {
            gauge: gauge.to_owned(),
            value,
        })
        .into();
    let lasting: Vec<StoredStatus> = [("a:slow", 3, Some(90)), ("a:wet", 1, None)]
        .map(|(status, times, left)| StoredStatus {
            status: status.to_owned(),
            times,
            left,
        })
        .into();
    let waiting = vec![StoredCooldown {
        name: "a:horn".to_owned(),
        left: 40,
        lasts: 900,
    }];
    let batch = TickBatch {
        gauge_saves: vec![GaugeSave {
            player: id(1),
            session: PlayerSession::FIRST,
            gauges: held.clone(),
        }],
        status_saves: vec![StatusSave {
            player: id(1),
            session: PlayerSession::FIRST,
            statuses: lasting.clone(),
        }],
        cooldown_saves: vec![CooldownSave {
            player: id(1),
            session: PlayerSession::FIRST,
            cooldowns: waiting.clone(),
        }],
        ..creating(1, 7, 10)
    };
    client.call_blocking(Request::CommitTick(batch)).unwrap();
    let dev = IdentityKey::dev_client;
    let loaded = found(load(&player_loads, dev(7)));
    assert_eq!((loaded.gauges, loaded.statuses), (held, lasting));
    assert_eq!(loaded.cooldowns, waiting);
    drop((client, player_loads));
    writer.shutdown().unwrap();
}

/// The places come back in the order they were left, whole in place of those before, and what no server writes is refused.
#[test]
fn a_player_comes_back_with_the_places_it_left() {
    let temp = TempDir::new("player-load-way");
    let WorldDb {
        mut client,
        player_loads,
        writer,
        ..
    } = open_world(&temp, DbSettings::default());
    let place = |realm, x, yaw| WayPlace {
        realm: RealmId::new(realm).unwrap(),
        pos: SubBlockPos::new(x, 8192, i32::MIN),
        yaw,
    };
    let of = |places: &[WayPlace]| WaySave {
        player: id(1),
        session: PlayerSession::FIRST,
        places: places.to_vec(),
    };
    let most: Vec<WayPlace> = (0..8).map(|n| place(n, -4096, u16::MAX)).collect();
    let batch = TickBatch {
        way_saves: vec![of(&most)],
        ..creating(1, 7, 10)
    };
    client.call_blocking(Request::CommitTick(batch)).unwrap();
    client
        .call_blocking(Request::CommitTick(creating(2, 8, 10)))
        .unwrap();
    let way = |raw| {
        load(&player_loads, IdentityKey::dev_client(raw)).map(|answer| match answer {
            PlayerLookup::Found(stored) => stored.way,
            PlayerLookup::Absent => panic!("no player"),
        })
    };
    assert_eq!(way(7).unwrap(), most);
    assert_eq!(way(8).unwrap(), []);

    let fewer = [place(0, 1, 2), place(3, 4, 5)];
    for places in [&fewer[..], &[], &fewer] {
        let batch = TickBatch {
            way_saves: vec![of(places)],
            ..TickBatch::default()
        };
        client.call_blocking(Request::CommitTick(batch)).unwrap();
        assert_eq!(way(7).unwrap(), places);
    }
    execute(&temp, "UPDATE player_way SET depth = 7 WHERE depth = 0");
    let refused = way(7);
    let corrupt = matches!(
        refused,
        Err(DbError::Corrupt {
            table: "player_way",
            ..
        })
    );
    assert!(corrupt, "{refused:?}");
    drop((client, player_loads));
    writer.shutdown().unwrap();
}

/// Each realm that a place of the player is of comes by its name, once, but for one that is ending.
#[test]
fn a_player_comes_back_with_the_names_of_its_realms() {
    let temp = TempDir::new("player-load-realms");
    let WorldDb {
        mut client,
        player_loads,
        writer,
        ..
    } = open_world(&temp, DbSettings::default());
    let place = |realm| WayPlace {
        realm: RealmId::new(realm).unwrap(),
        pos: SubBlockPos::new(1, 2, 3),
        yaw: 0,
    };
    let batch = TickBatch {
        way_saves: vec![WaySave {
            player: id(1),
            session: PlayerSession::FIRST,
            places: [0, 2, 3, 1].map(place).to_vec(),
        }],
        ..creating(1, 7, 10)
    };
    client.call_blocking(Request::CommitTick(batch)).unwrap();
    execute(
        &temp,
        "INSERT INTO realm_land (id, hash, format, data) VALUES (1, zeroblob(32), 1, x'00')",
    );
    execute(
        &temp,
        "INSERT INTO realm (id, name, key, seed, land, generator, state, made) VALUES \
         (1, 'a:one', '', 0, 1, 0, 0, 0), (2, 'a:two', 'k', 0, 1, 0, 0, 0), \
         (3, 'a:over', '', 0, 1, 0, 1, 0), (4, 'a:other', '', 0, 1, 0, 0, 0)",
    );
    execute(&temp, "UPDATE player_state SET realm = 2 WHERE player = 1");
    let named = |id, name: &str, key: &str| NamedRealm {
        id: RealmId::new(id).unwrap(),
        name: name.to_owned(),
        key: key.to_owned(),
    };
    let stored = found(load(&player_loads, IdentityKey::dev_client(7)));
    assert_eq!(
        stored.realms,
        [named(1, "a:one", ""), named(2, "a:two", "k")]
    );
    drop((client, player_loads));
    writer.shutdown().unwrap();
}

/// The stacks of a set put aside, and those inside them, come with the player, under the set's name and apart
/// from what it holds.
#[test]
fn a_player_comes_back_with_its_mode_and_what_it_has_aside() {
    let temp = TempDir::new("player-load-mode");
    let WorldDb {
        mut client,
        player_loads,
        writer,
        ..
    } = open_world(&temp, DbSettings::default());
    let item = |raw| game_protocol::ItemId::new(raw).unwrap();
    let first = client
        .reserve_item_ids_blocking(NonZeroU32::new(4).unwrap())
        .unwrap();
    assert_eq!(first, item(1));
    let make = |raw, owner, slot| ItemOp::Create {
        stack: Stack {
            item: item(raw),
            at: ItemSlot { owner, slot },
            quantity: NonZeroU16::MIN,
        },
        name: "a:bag".to_owned(),
    };
    let number = NonZeroU8::new(255).unwrap();
    let batch = TickBatch {
        items: vec![
            make(1, ItemOwner::Player(id(1)), 3),
            make(2, ItemOwner::Aside(id(1), number), 3),
            make(3, ItemOwner::Item(item(2)), 0),
        ],
        mode_saves: vec![ModeSave {
            player: id(1),
            session: PlayerSession::FIRST,
            mode: None,
            holds: "a:set".to_owned(),
            aside: vec![(number, String::new())],
        }],
        ..creating(1, 7, 10)
    };
    client.call_blocking(Request::CommitTick(batch)).unwrap();
    // The next player's sets begin where this one's end.
    client
        .call_blocking(Request::CommitTick(creating(2, 8, 10)))
        .unwrap();
    let ids = |stacks: &[StoredStack]| -> Vec<(u64, usize)> {
        (stacks.iter())
            .map(|stack| (stack.item.get(), stack.inside.len()))
            .collect()
    };
    let loaded = found(load(&player_loads, IdentityKey::dev_client(7)));
    assert_eq!(ids(&loaded.items), [(1, 0)]);
    let mode = loaded.mode.unwrap();
    assert_eq!((mode.mode, mode.holds.as_str()), (None, "a:set"));
    let [set] = &mode.aside[..] else {
        panic!("{:?}", mode.aside);
    };
    assert_eq!((set.number, set.name.as_str()), (number, ""));
    assert_eq!(ids(&set.items), [(2, 1)]);
    let other = found(load(&player_loads, IdentityKey::dev_client(8)));
    assert_eq!((other.mode, other.items.len()), (None::<StoredMode>, 0));
    drop((client, player_loads));
    writer.shutdown().unwrap();
}
