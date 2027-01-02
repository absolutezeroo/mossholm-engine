//! Chunk loads through a real writer thread and file: answers, corruption, loads served while
//! a write is stalled, one snapshot per load, shutdown with full queues, reader PRAGMAs.

use std::num::{NonZeroU16, NonZeroU32};
use std::time::{Duration, Instant};

use game_protocol::{ItemId, PlayerId};
use game_voxel::{
    BlockId, BlockPos, ChunkPos, ChunkRevision, ChunkStorage, SubBlockPos,
    chunk::MAX_COMPRESSED_CHUNK_LEN,
};
use sqlx::{ConnectOptions, Connection};

use super::load_with;
use crate::database::reader_options;
use crate::test_support::{
    TempDir, block_on, commit, edit, hold_write_lock, key, next_reply, open, open_world,
    release_write_lock, uniform_checkpoint,
};
use crate::{
    ChunkKey, ChunkLoads, ColumnKey, CreatureKey, CreatureRecord, CreatureWrite, DbClient, DbError,
    DbSettings, IdentityKey, ItemOp, ItemOwner, ItemSlot, LandGiven, LandLack, LoadAnswer,
    LyingPlace, LyingWrite, MAX_CREATURE_SAVED_STATUSES, MAX_CREATURE_TRAITS, MAX_STATUS_LEFT,
    NewPlayer, Outcome, PlayerSnapshot, RealmId, Request, Stack, StoredChunk, StoredGauge,
    StoredStatus, StoredTrait, StoredTrust, TickBatch, WorldDb,
};

/// Loads `chunk` on another thread and waits (real time, bounded) for its answer.
fn load(loads: &ChunkLoads, chunk: ChunkKey) -> LoadAnswer {
    let loads = loads.clone();
    let (answer_tx, answer) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = answer_tx.send(loads.load_blocking(chunk));
    });
    answer
        .recv_timeout(Duration::from_secs(10))
        .expect("no load answer")
}

#[test]
fn a_load_answers_the_checkpoint_and_journal_nothing_or_corruption() {
    let temp = TempDir::new("loads");
    let WorldDb {
        mut client,
        loads,
        writer,
        ..
    } = open_world(&temp, DbSettings::default());
    let batch = TickBatch {
        edits: vec![edit(key(2), 1, 0, 1), edit(key(3), 1, 0, 1)],
        checkpoints: vec![uniform_checkpoint(key(1), 4, 5)],
        ..Default::default()
    };
    let committed = client.call_blocking(Request::CommitTick(batch));
    assert!(
        matches!(committed, Ok(Outcome::TickCommitted(_))),
        "{committed:?}"
    );
    // Chunk 2 gets its first checkpoint, then two more edits (in two ticks).
    for batch in [
        TickBatch {
            edits: Vec::new(),
            checkpoints: vec![uniform_checkpoint(key(2), 1, 1)],
            ..Default::default()
        },
        TickBatch {
            edits: vec![edit(key(2), 2, 9, 7), edit(key(2), 3, 9, 0)],
            checkpoints: Vec::new(),
            ..Default::default()
        },
    ] {
        client.call_blocking(Request::CommitTick(batch)).unwrap();
    }
    let stored = load(&loads, key(1)).unwrap().unwrap();
    assert_eq!(stored.revision, ChunkRevision(4));
    assert!(stored.edits.is_empty());
    assert_eq!(
        stored.blob.decode().unwrap(),
        ChunkStorage::Uniform(BlockId(5))
    );

    let StoredChunk {
        revision, edits, ..
    } = load(&loads, key(2)).unwrap().unwrap();
    assert_eq!(revision, ChunkRevision(1));
    assert_eq!(edits, [edit(key(2), 2, 9, 7), edit(key(2), 3, 9, 0)]);

    assert_eq!(load(&loads, key(9)).unwrap(), None);

    // Journal rows without a checkpoint: corruption to quarantine, never "absent".
    let corrupt = load(&loads, key(3));
    assert!(
        matches!(
            corrupt,
            Err(DbError::Corrupt {
                table: "chunk_edits",
                ..
            })
        ),
        "{corrupt:?}"
    );
    writer.shutdown().unwrap();
}

#[test]
fn a_load_is_served_while_a_write_waits_for_the_lock() {
    let temp = TempDir::new("load-beside-write");
    let settings = DbSettings {
        busy_timeout: Duration::from_secs(20),
        ..DbSettings::default()
    };
    let WorldDb {
        mut client,
        loads,
        writer,
        ..
    } = open_world(&temp, settings);
    client
        .call_blocking(Request::CommitTick(TickBatch {
            edits: Vec::new(),
            checkpoints: vec![uniform_checkpoint(key(1), 1, 3)],
            ..Default::default()
        }))
        .unwrap();

    // Another connection takes the write lock and keeps it.
    let blocker = block_on(hold_write_lock(&temp));
    // The writer now waits for the lock on this tick...
    let write = client
        .try_send(Request::CommitTick(TickBatch {
            edits: vec![edit(key(1), 2, 0, 0)],
            checkpoints: Vec::new(),
            ..Default::default()
        }))
        .unwrap();
    // ...and a load still answers (before this step, loads queued behind writes).
    let loaded = load(&loads, key(1));
    assert_eq!(loaded.unwrap().unwrap().revision, ChunkRevision(1));
    assert!(
        client.try_recv().unwrap().is_none(),
        "the write was not stalled"
    );

    // Released: the write commits.
    block_on(release_write_lock(blocker));
    let reply = next_reply(&mut client);
    assert_eq!(reply.id, write);
    assert!(reply.result.is_ok(), "{:?}", reply.result);
    writer.shutdown().unwrap();
}

#[test]
fn a_checkpoint_committed_during_a_load_does_not_reach_it() {
    let temp = TempDir::new("load-snapshot");
    let settings = DbSettings::default();
    block_on(async {
        let db = open(&temp).await;
        commit(
            &db,
            TickBatch {
                edits: Vec::new(),
                checkpoints: vec![uniform_checkpoint(key(1), 1, 3)],
                ..Default::default()
            },
        )
        .await;
        commit(
            &db,
            TickBatch {
                edits: vec![edit(key(1), 2, 4, 6)],
                checkpoints: Vec::new(),
                ..Default::default()
            },
        )
        .await;
        let mut reader = reader_options(&temp.db(), &settings)
            .connect()
            .await
            .unwrap();
        // Between the load's two statements, the chunk is checkpointed (its journal deleted).
        let loaded = load_with(&mut reader, key(1), async || {
            commit(
                &db,
                TickBatch {
                    edits: Vec::new(),
                    checkpoints: vec![uniform_checkpoint(key(1), 2, 7)],
                    ..Default::default()
                },
            )
            .await;
        })
        .await
        .unwrap()
        .unwrap();
        // The old checkpoint with its journal row: one consistent snapshot, no edit lost.
        assert_eq!(loaded.revision, ChunkRevision(1));
        assert_eq!(loaded.edits, [edit(key(1), 2, 4, 6)]);
        // The next load sees the new checkpoint alone.
        let next = load_with(&mut reader, key(1), async || {})
            .await
            .unwrap()
            .unwrap();
        assert_eq!(next.revision, ChunkRevision(2));
        assert!(next.edits.is_empty());
        assert_eq!(
            next.blob.decode().unwrap(),
            ChunkStorage::Uniform(BlockId(7))
        );
        reader.close().await.unwrap();
        db.close().await.unwrap();
    });
}

#[test]
fn rows_a_build_never_writes_are_corrupt() {
    let temp = TempDir::new("load-corrupt");
    let settings = DbSettings::default();
    block_on(async {
        let db = open(&temp).await;
        commit(
            &db,
            TickBatch {
                edits: Vec::new(),
                checkpoints: vec![
                    uniform_checkpoint(key(1), 1, 3),
                    uniform_checkpoint(key(2), 1, 3),
                ],
                ..Default::default()
            },
        )
        .await;
        // A journal row that skips a revision.
        sqlx::query(
            "INSERT INTO chunk_edits (chunk, seq, revision, local, block) VALUES (?1, 90, 5, 0, 0)",
        )
        .bind(key(1).get())
        .execute(db.writer())
        .await
        .unwrap();
        // Data past the bound, written by something that ignored the schema's CHECKs.
        sqlx::query("PRAGMA ignore_check_constraints = ON")
            .execute(db.writer())
            .await
            .unwrap();
        sqlx::query("UPDATE chunk SET data = zeroblob(?2) WHERE key = ?1")
            .bind(key(2).get())
            .bind(i64::try_from(MAX_COMPRESSED_CHUNK_LEN + 1).unwrap())
            .execute(db.writer())
            .await
            .unwrap();
        let mut reader = reader_options(&temp.db(), &settings)
            .connect()
            .await
            .unwrap();
        for (chunk, table) in [(key(1), "chunk_edits"), (key(2), "chunk")] {
            let result = load_with(&mut reader, chunk, async || {}).await;
            assert!(
                matches!(&result, Err(DbError::Corrupt { table: t, .. }) if *t == table),
                "{result:?}"
            );
        }
        reader.close().await.unwrap();
        db.close().await.unwrap();
    });
}

/// And W5 for a fluid layer: a layer past the bound, or a layer's codec without its bytes,
/// written by something that ignored the schema's CHECKs, is corrupt (quarantine), never
/// allocated nor read as no layer.
#[test]
fn an_oversized_or_partial_layer_is_corrupt() {
    let temp = TempDir::new("load-corrupt-layer");
    let settings = DbSettings::default();
    block_on(async {
        let db = open(&temp).await;
        commit(
            &db,
            TickBatch {
                checkpoints: vec![
                    uniform_checkpoint(key(1), 1, 3),
                    uniform_checkpoint(key(2), 1, 3),
                    uniform_checkpoint(key(3), 1, 3),
                    uniform_checkpoint(key(4), 1, 3),
                ],
                ..Default::default()
            },
        )
        .await;
        sqlx::query("PRAGMA ignore_check_constraints = ON")
            .execute(db.writer())
            .await
            .unwrap();
        sqlx::query("UPDATE chunk SET fluids_codec = 1, fluids = zeroblob(?2) WHERE key = ?1")
            .bind(key(3).get())
            .bind(i64::try_from(MAX_COMPRESSED_CHUNK_LEN + 1).unwrap())
            .execute(db.writer())
            .await
            .unwrap();
        sqlx::query("UPDATE chunk SET fluids_codec = NULL, fluids = x'00' WHERE key = ?1")
            .bind(key(4).get())
            .execute(db.writer())
            .await
            .unwrap();
        sqlx::query("UPDATE chunk SET parts_codec = 1, parts = zeroblob(?2) WHERE key = ?1")
            .bind(key(1).get())
            .bind(i64::try_from(MAX_COMPRESSED_CHUNK_LEN + 1).unwrap())
            .execute(db.writer())
            .await
            .unwrap();
        sqlx::query("UPDATE chunk SET parts_codec = 1, parts = NULL WHERE key = ?1")
            .bind(key(2).get())
            .execute(db.writer())
            .await
            .unwrap();
        let mut reader = reader_options(&temp.db(), &settings)
            .connect()
            .await
            .unwrap();
        for chunk in [key(1), key(2), key(3), key(4)] {
            let result = load_with(&mut reader, chunk, async || {}).await;
            assert!(
                matches!(&result, Err(DbError::Corrupt { table: "chunk", .. })),
                "{result:?}"
            );
        }
        reader.close().await.unwrap();
        db.close().await.unwrap();
    });
}

#[test]
fn a_reader_is_read_only_without_a_memory_map() {
    let temp = TempDir::new("reader-pragmas");
    let settings = DbSettings::default();
    block_on(async {
        let db = open(&temp).await;
        let mut reader = reader_options(&temp.db(), &settings)
            .connect()
            .await
            .unwrap();
        let mmap: i64 = sqlx::query_scalar("PRAGMA mmap_size")
            .fetch_one(&mut reader)
            .await
            .unwrap();
        assert_eq!(mmap, 0);
        let busy: i64 = sqlx::query_scalar("PRAGMA busy_timeout")
            .fetch_one(&mut reader)
            .await
            .unwrap();
        assert_eq!(
            busy,
            i64::try_from(settings.busy_timeout.as_millis()).unwrap()
        );
        let write = sqlx::query("INSERT INTO world_meta (key, value) VALUES ('x', 'y')")
            .execute(&mut reader)
            .await;
        assert!(write.is_err(), "a reader wrote");
        reader.close().await.unwrap();
        db.close().await.unwrap();
    });
}

/// Failed before (the reader stopped when an answer could not be delivered): a
/// load whose caller gave up is served and its answer dropped; the only reader goes on.
#[test]
fn a_load_whose_caller_gave_up_does_not_stop_its_reader() {
    let temp = TempDir::new("load-gave-up");
    let settings = DbSettings {
        read_connections: 1,
        ..DbSettings::default()
    };
    let WorldDb { loads, writer, .. } = open_world(&temp, settings);
    for x in 0..4 {
        let (reply, answer) = async_channel::bounded(1);
        drop(answer);
        loads
            .requests
            .send_blocking(super::LoadRequest::Chunk {
                chunk: key(x),
                reply,
            })
            .unwrap();
    }
    assert_eq!(
        load(&loads, key(9)).unwrap(),
        None,
        "the reader still serves"
    );
    writer.shutdown().unwrap();
}

/// Shutdown while loads are queued and others wait for room: it ends, and every load still
/// waiting gets `Closed`.
#[test]
fn shutdown_ends_with_loads_queued_and_waiting() {
    let temp = TempDir::new("load-shutdown");
    let settings = DbSettings {
        queue_capacity: 1,
        read_connections: 1,
        ..DbSettings::default()
    };
    let WorldDb { loads, writer, .. } = open_world(&temp, settings);
    let callers: Vec<_> = (0..8)
        .map(|x| {
            let loads = loads.clone();
            std::thread::spawn(move || {
                // Until the database stops: answers, then `Closed`. Counts the answers.
                let mut answers = 0_usize;
                loop {
                    match loads.load_blocking(key(x)) {
                        Ok(_) => answers += 1,
                        Err(DbError::Closed) => return answers,
                        Err(other) => panic!("{other:?}"),
                    }
                }
            })
        })
        .collect();
    std::thread::sleep(Duration::from_millis(50));
    let (done_tx, done) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = done_tx.send(writer.shutdown());
    });
    let ended = done.recv_timeout(Duration::from_secs(10));
    assert!(matches!(ended, Ok(Ok(()))), "{ended:?}");
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut answers = 0;
    for caller in callers {
        while !caller.is_finished() {
            assert!(Instant::now() < deadline, "a load never ended");
            std::thread::sleep(Duration::from_millis(5));
        }
        answers += caller.join().unwrap();
    }
    // Real answers came back (loads were served), then every caller saw `Closed`.
    assert!(answers > 0);
}

/// An abandoned load is not read: with one reader, 20,000 abandoned loads cost far less than as
/// many reads, as this machine makes them.
#[test]
fn an_abandoned_load_is_skipped_unread() {
    let temp = TempDir::new("load-abandoned");
    let settings = DbSettings {
        read_connections: 1,
        ..DbSettings::default()
    };
    let WorldDb { loads, writer, .. } = open_world(&temp, settings);
    let started = Instant::now();
    for x in 0..1_000 {
        assert_eq!(loads.load_blocking(key(x % 64)).unwrap(), None);
    }
    let reads = started.elapsed() * 20;
    let started = Instant::now();
    for x in 0..20_000 {
        let (reply, answer) = async_channel::bounded(1);
        drop(answer);
        loads
            .requests
            .send_blocking(super::LoadRequest::Chunk {
                chunk: key(x % 64),
                reply,
            })
            .unwrap();
    }
    assert_eq!(load(&loads, key(9)).unwrap(), None);
    // 20,000 reads take about 2 s at ~100 µs each (the load bench); skipped, a few milliseconds
    // of channel traffic.
    let skipped = started.elapsed();
    assert!(skipped < reads / 2, "{skipped:?}, {reads:?} if read");
    writer.shutdown().unwrap();
}

/// ADR 0036 (amendment) and ADR 0047: a checkpoint's second and fluid layers, and
/// the journal's second parts and fluids, each apart from the others, are written and loaded back; a later checkpoint without a layer clears it.
#[test]
fn a_load_answers_the_layers_and_the_journals_parts_and_fluids() {
    let temp = TempDir::new("loads-parts");
    let WorldDb {
        mut client,
        loads,
        writer,
        ..
    } = open_world(&temp, DbSettings::default());
    let mut with_layer = uniform_checkpoint(key(1), 4, 5);
    with_layer.parts = Some(
        crate::ChunkBlob::from_payload(&game_protocol::ChunkPayload::Uniform(BlockId(6))).unwrap(),
    );
    with_layer.fluids = Some(
        crate::ChunkBlob::from_payload(&game_protocol::ChunkPayload::Uniform(BlockId(9))).unwrap(),
    );
    let mut mixed = edit(key(1), 5, 3, 7);
    mixed.second = BlockId(8);
    mixed.fluid = BlockId(10);
    for batch in [
        TickBatch {
            checkpoints: vec![with_layer],
            ..Default::default()
        },
        TickBatch {
            edits: vec![mixed],
            ..Default::default()
        },
    ] {
        client.call_blocking(Request::CommitTick(batch)).unwrap();
    }
    let stored = load(&loads, key(1)).unwrap().unwrap();
    assert_eq!(
        stored.parts.map(|parts| parts.decode().unwrap()),
        Some(ChunkStorage::Uniform(BlockId(6)))
    );
    assert_eq!(
        stored.fluids.map(|fluids| fluids.decode().unwrap()),
        Some(ChunkStorage::Uniform(BlockId(9)))
    );
    assert_eq!(stored.edits, [mixed]);
    client
        .call_blocking(Request::CommitTick(TickBatch {
            checkpoints: vec![uniform_checkpoint(key(1), 5, 5)],
            ..Default::default()
        }))
        .unwrap();
    let stored = load(&loads, key(1)).unwrap().unwrap();
    assert_eq!((stored.parts, stored.fluids), (None, None));
    assert!(stored.edits.is_empty());
    writer.shutdown().unwrap();
}

/// A container's stacks are those committed for its cell, in slot order; a cell nothing was
/// put in has none, and one outside the world is not read.
#[test]
fn a_containers_stacks_are_read_by_its_cell() {
    let temp = TempDir::new("container-load");
    let WorldDb {
        mut client,
        loads,
        writer,
        ..
    } = open_world(&temp, DbSettings::default());
    let cell = BlockPos::new(-3, 70, 40);
    let first = client
        .reserve_item_ids_blocking(NonZeroU32::new(4).unwrap())
        .unwrap();
    let second = first.next().unwrap();
    let create = |item, slot, quantity, name: &str| {
        let stack = Stack {
            item,
            at: ItemSlot {
                owner: ItemOwner::Block(RealmId::MAIN, cell),
                slot,
            },
            quantity: NonZeroU16::new(quantity).unwrap(),
        };
        ItemOp::Create {
            stack,
            name: name.to_owned(),
        }
    };
    let batch = TickBatch {
        items: vec![
            create(first, 5, 3, "ns:late"),
            create(second, 1, 9, "ns:early"),
        ],
        ..Default::default()
    };
    let committed = client.call_blocking(Request::CommitTick(batch));
    assert!(
        matches!(committed, Ok(Outcome::TickCommitted(_))),
        "{committed:?}"
    );

    let load_in = |realm, cell| {
        let mut pending = loads.try_load_container(realm, cell).expect("queued");
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match pending.try_answer() {
                Ok(answer) => break answer,
                Err(still) => pending = still,
            }
            assert!(Instant::now() < deadline, "no load answer");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    let load = |cell| load_in(RealmId::MAIN, cell);
    let held: Vec<(u16, u16, String)> = load(cell)
        .expect("read")
        .into_iter()
        .map(|stack| (stack.slot, stack.quantity.get(), stack.name))
        .collect();
    assert_eq!(
        held,
        [(1, 9, "ns:early".to_owned()), (5, 3, "ns:late".to_owned())]
    );
    let beside = BlockPos::new(cell.x + 1, cell.y, cell.z);
    assert_eq!(load(beside).expect("read"), []);
    // The same cell of another realm is another container.
    let elsewhere = RealmId::new(1).unwrap();
    assert_eq!(load_in(elsewhere, cell).expect("read"), []);
    let outside = BlockPos::new(0, i32::MAX, 0);
    assert!(matches!(load(outside), Err(DbError::InvalidRead(_))));
    drop(client);
    writer.shutdown().unwrap();
}

/// A creature is one row wherever it goes, with its gauges; one that is gone never gives its number back.
#[test]
fn the_creatures_of_a_chunk_are_read_as_they_were_left() {
    let temp = TempDir::new("creature-load");
    let WorldDb {
        mut client,
        loads,
        writer,
        ..
    } = open_world(&temp, DbSettings::default());
    let commit = |client: &mut DbClient, batch| {
        let done = client.call_blocking(Request::CommitTick(batch));
        assert!(matches!(done, Ok(Outcome::TickCommitted(_))), "{done:?}");
    };
    let load = |chunk| {
        let mut pending = loads.try_load_creatures(chunk).expect("queued");
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match pending.try_answer() {
                Ok(answer) => break answer.expect("read").creatures,
                Err(still) => pending = still,
            }
            assert!(Instant::now() < deadline, "no load answer");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    let [here, beside] = [-3, -2].map(|x| ChunkKey::main(ChunkPos::new(x, 1, 2)).unwrap());
    let key = |key| CreatureKey::new(key).unwrap();
    let record = |x, saved, gauges: &[(&str, i32)]| CreatureRecord {
        kind: "ns:walker".to_owned(),
        at: SubBlockPos::new(x, 5, -6),
        yaw: 9,
        born: 1,
        saved,
        mother: CreatureKey::new(x.into()),
        became: saved / 2,
        sooner: saved / 3,
        home: (x > 1).then(|| SubBlockPos::new(-x, 5, 6)),
        gauges: (gauges.iter())
            .map(|&(gauge, value)| StoredGauge {
                gauge: gauge.to_owned(),
                value,
            })
            .collect(),
        trusts: Vec::new(),
        statuses: Vec::new(),
        coat: (x > 1).then_some(9),
        traits: Vec::new(),
        data: (x > 1).then(|| vec![0, 7, 255]),
    };
    let puts = |at, chunk, record| CreatureWrite {
        key: key(at),
        from: Vec::new(),
        now: Some((chunk, record)),
    };
    let given = LandGiven {
        spawn: "ns:walkers".to_owned(),
        piece: ColumnKey::of_chunk(here),
    };
    commit(
        &mut client,
        TickBatch {
            creatures: vec![
                puts(1, here, record(1, 2, &[("ns:hunger", 10), ("ns:fear", 0)])),
                puts(2, here, record(2, 2, &[])),
                puts(3, here, record(3, 2, &[("ns:hunger", 3)])),
            ],
            land_given: vec![given.clone()],
            ..Default::default()
        },
    );
    assert_eq!(load(here).len(), 3);
    assert_eq!(load(beside), []);
    // One goes over into the other chunk, one is no more; the land is given once.
    commit(
        &mut client,
        TickBatch {
            creatures: vec![
                puts(1, beside, record(8, 5, &[("ns:hunger", 4)])),
                CreatureWrite {
                    key: key(3),
                    from: Vec::new(),
                    now: None,
                },
            ],
            land_given: vec![given.clone()],
            ..Default::default()
        },
    );
    assert_eq!(load(here), [(key(2), record(2, 2, &[]))]);
    // A gauge that was not named keeps what it had.
    let gone_over = record(8, 5, &[("ns:fear", 0), ("ns:hunger", 4)]);
    assert_eq!(load(beside), [(key(1), gone_over)]);
    let mut index = loads.load_realm_blocking(RealmId::MAIN).unwrap().creatures;
    index.chunks.sort_unstable();
    assert_eq!(index.chunks, [here, beside]);
    assert_eq!((index.last, index.given), (3, vec![given]));
    // A region that lacks some has one row, and none once it lacks none.
    let lacks = |lack, gone, since| LandLack {
        spawn: "ns:walkers".to_owned(),
        region: ColumnKey::of_chunk(here),
        lack,
        gone,
        since,
    };
    for (lack, gone, since) in [(2000, 2, 5), (0, 2, 9), (0, 0, 12)] {
        let batch = TickBatch {
            land_lacks: vec![lacks(lack, gone, since)],
            ..Default::default()
        };
        commit(&mut client, batch);
        let kept: Vec<LandLack> = (gone > 0)
            .then(|| lacks(lack, gone, since))
            .into_iter()
            .collect();
        assert_eq!(
            loads
                .load_realm_blocking(RealmId::MAIN)
                .unwrap()
                .creatures
                .lacks,
            kept
        );
    }
    // What no server means halts nothing before it is written.
    let mut refused = record(1, 2, &[]);
    refused.kind = "No Name".to_owned();
    let refused = client.call_blocking(Request::CommitTick(TickBatch {
        creatures: vec![puts(4, here, refused)],
        ..Default::default()
    }));
    assert!(matches!(refused, Err(DbError::InvalidBatch(_))));
    drop(client);
    writer.shutdown().unwrap();
}

/// Whom a creature trusts is written whole each time; a player the world does not have stops no commit.
#[test]
fn whom_a_creature_trusts_is_read_with_it() {
    let temp = TempDir::new("creature-trust");
    let WorldDb {
        mut client,
        loads,
        writer,
        ..
    } = open_world(&temp, DbSettings::default());
    let here = ChunkKey::main(ChunkPos::new(1, 0, 0)).unwrap();
    let trust = |player, value| StoredTrust {
        player: PlayerId::new(player).unwrap(),
        value,
        seen: 7,
    };
    let puts = |trusts: Vec<StoredTrust>| CreatureWrite {
        key: CreatureKey::new(1).unwrap(),
        from: Vec::new(),
        now: Some((
            here,
            CreatureRecord {
                kind: "ns:walker".to_owned(),
                at: SubBlockPos::new(1, 2, 3),
                yaw: 0,
                born: 1,
                saved: 8,
                mother: None,
                became: 1,
                sooner: 0,
                home: None,
                gauges: Vec::new(),
                trusts,
                statuses: Vec::new(),
                coat: None,
                traits: Vec::new(),
                data: None,
            },
        )),
    };
    let new_players = [1, 2].map(|raw| NewPlayer {
        player: PlayerId::new(raw).unwrap(),
        identity: IdentityKey::dev_client(raw.into()),
        snapshot: PlayerSnapshot {
            realm: RealmId::MAIN,
            pos: SubBlockPos::new(0, 0, 0),
            yaw: 0,
            flying: false,
            noclip: false,
        },
    });
    let mut commit = |batch| {
        let done = client.call_blocking(Request::CommitTick(batch));
        assert!(matches!(done, Ok(Outcome::TickCommitted(_))), "{done:?}");
        let mut pending = loads.try_load_creatures(here).expect("queued");
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match pending.try_answer() {
                Ok(answer) => break answer.expect("read").creatures[0].1.trusts.clone(),
                Err(still) => pending = still,
            }
            assert!(Instant::now() < deadline, "no load answer");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    let kept = commit(TickBatch {
        new_players: new_players.into(),
        creatures: vec![puts(vec![trust(1, 5000), trust(2, 100_000), trust(9, 1)])],
        ..Default::default()
    });
    assert_eq!(kept, [trust(1, 5000), trust(2, 100_000)]);
    let kept = commit(TickBatch {
        creatures: vec![puts(vec![trust(2, 40)])],
        ..Default::default()
    });
    assert_eq!(kept, [trust(2, 40)]);
    drop(client);
    writer.shutdown().unwrap();
    for refused in [
        vec![trust(1, 0)],
        vec![trust(1, 100_001)],
        vec![trust(1, 1); 9],
    ] {
        // A world each: the first refusal halts its journal, and all that follows is refused for that.
        let temp = TempDir::new("creature-trust-refused");
        let WorldDb {
            mut client, writer, ..
        } = open_world(&temp, DbSettings::default());
        let refused = client.call_blocking(Request::CommitTick(TickBatch {
            creatures: vec![puts(refused)],
            ..Default::default()
        }));
        assert!(
            matches!(refused, Err(DbError::InvalidBatch(_))),
            "{refused:?}"
        );
        drop(client);
        writer.shutdown().unwrap();
    }
}

/// What lies in a chunk is read with where it lies, wherever it came from; one picked up or destroyed leaves
/// no row, and the opening names the chunks where some are left.
#[test]
fn what_lies_in_a_chunk_is_read_with_its_place() {
    let temp = TempDir::new("lying-load");
    let WorldDb {
        mut client,
        loads,
        writer,
        ..
    } = open_world(&temp, DbSettings::default());
    let commit = |client: &mut DbClient, batch| {
        let done = client.call_blocking(Request::CommitTick(batch));
        assert!(matches!(done, Ok(Outcome::TickCommitted(_))), "{done:?}");
    };
    let (here, beside) = (ChunkPos::new(-3, 1, 2), ChunkPos::new(-2, 1, 2));
    let first = client
        .reserve_item_ids_blocking(NonZeroU32::new(8).unwrap())
        .unwrap();
    let ids: Vec<ItemId> = std::iter::successors(Some(first), |id| id.next())
        .take(3)
        .collect();
    let three = NonZeroU16::new(3).unwrap();
    let on = |item, chunk, slot| Stack {
        item,
        at: ItemSlot {
            owner: ItemOwner::Lying(RealmId::MAIN, chunk),
            slot,
        },
        quantity: three,
    };
    let create = |item, slot| ItemOp::Create {
        stack: on(item, here, slot),
        name: "ns:thing".to_owned(),
    };
    let at = |x, left| LyingPlace {
        at: SubBlockPos::new(x, 5, -6),
        left,
        gathered: left.map(|_| false),
    };
    let write = |chunk, item, place| LyingWrite {
        chunk: ChunkKey::main(chunk).unwrap(),
        item,
        place,
    };
    let batch = TickBatch {
        items: vec![create(ids[0], 4), create(ids[1], 0), create(ids[2], 2)],
        lying: vec![
            write(here, ids[0], at(1, Some(90))),
            write(here, ids[1], at(2, None)),
        ],
        ..Default::default()
    };
    commit(&mut client, batch);
    let load = |chunk| {
        let mut pending = loads
            .try_load_lying(ChunkKey::main(chunk).unwrap())
            .expect("queued");
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match pending.try_answer() {
                Ok(answer) => break answer.expect("read"),
                Err(still) => pending = still,
            }
            assert!(Instant::now() < deadline, "no load answer");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    let found = |chunk| -> Vec<(ItemId, u16, Option<LyingPlace>)> {
        let lying = load(chunk).into_iter();
        lying
            .map(|lying| (lying.stack.item, lying.stack.slot, lying.place))
            .collect()
    };
    // The one whose place was never written is there all the same.
    assert_eq!(
        found(here),
        [
            (ids[1], 0, Some(at(2, None))),
            (ids[2], 2, None),
            (ids[0], 4, Some(at(1, Some(90)))),
        ]
    );
    assert_eq!(found(beside), []);

    // One goes over into the other chunk, one goes into a container, one is gone.
    let cell = BlockPos::new(1, 2, 3);
    let batch = TickBatch {
        items: vec![
            ItemOp::Move {
                from: on(ids[0], here, 4),
                to: on(ids[0], beside, 0).at,
            },
            ItemOp::Move {
                from: on(ids[1], here, 0),
                to: ItemSlot {
                    owner: ItemOwner::Block(RealmId::MAIN, cell),
                    slot: 0,
                },
            },
            ItemOp::Destroy {
                from: on(ids[2], here, 2),
                count: three,
            },
        ],
        // Told of one that somebody took in the same tick: left alone.
        lying: vec![
            write(beside, ids[0], at(9, Some(60))),
            write(here, ids[1], at(9, None)),
        ],
        ..Default::default()
    };
    commit(&mut client, batch);
    assert_eq!(found(here), []);
    assert_eq!(found(beside), [(ids[0], 0, Some(at(9, Some(60))))]);
    let chunks = loads.load_realm_blocking(RealmId::MAIN).unwrap().lying;
    assert_eq!(chunks, [ChunkKey::main(beside).unwrap()]);
    drop(client);
    writer.shutdown().unwrap();
}

/// What lasts on a creature is written whole each time and goes with it.
#[test]
fn what_lasts_on_a_creature_is_read_with_it() {
    let temp = TempDir::new("creature-status");
    let WorldDb {
        mut client,
        loads,
        writer,
        ..
    } = open_world(&temp, DbSettings::default());
    let here = ChunkKey::main(ChunkPos::new(1, 0, 0)).unwrap();
    let status = |status: &str, times, left| StoredStatus {
        status: status.to_owned(),
        times,
        left,
    };
    let puts = |statuses: Vec<StoredStatus>| CreatureWrite {
        key: CreatureKey::new(1).unwrap(),
        from: Vec::new(),
        now: Some((
            here,
            CreatureRecord {
                kind: "ns:walker".to_owned(),
                at: SubBlockPos::new(1, 2, 3),
                yaw: 0,
                born: 1,
                saved: 8,
                mother: None,
                became: 1,
                sooner: 0,
                home: None,
                gauges: Vec::new(),
                trusts: Vec::new(),
                statuses,
                coat: None,
                traits: Vec::new(),
                data: None,
            },
        )),
    };
    let mut commit_then_read = |write| {
        let done = client.call_blocking(Request::CommitTick(TickBatch {
            creatures: vec![write],
            ..Default::default()
        }));
        assert!(matches!(done, Ok(Outcome::TickCommitted(_))), "{done:?}");
        let mut pending = loads.try_load_creatures(here).expect("queued");
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match pending.try_answer() {
                Ok(answer) => break answer.expect("read").creatures,
                Err(still) => pending = still,
            }
            assert!(Instant::now() < deadline, "no load answer");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    let both = vec![
        status("ns:slow", 2, Some(90)),
        status("ns:wet", u8::MAX, None),
    ];
    let kept = commit_then_read(puts(both.clone()));
    assert_eq!(kept[0].1.statuses, both);
    let one = vec![status("ns:wet", 1, Some(MAX_STATUS_LEFT))];
    let kept = commit_then_read(puts(one.clone()));
    assert_eq!(kept[0].1.statuses, one);
    // It goes, and another takes its number's rows nowhere.
    let gone = CreatureWrite {
        key: CreatureKey::new(1).unwrap(),
        from: Vec::new(),
        now: None,
    };
    assert_eq!(commit_then_read(gone), []);
    let kept = commit_then_read(puts(Vec::new()));
    assert_eq!(kept[0].1.statuses, []);
    let many = vec![status("ns:slow", 1, None); MAX_CREATURE_SAVED_STATUSES + 1];
    drop(client);
    writer.shutdown().unwrap();
    for refused in [
        many,
        vec![status("ns:slow", 0, None)],
        vec![status("ns:slow", 1, Some(0))],
        vec![status("ns:slow", 1, Some(MAX_STATUS_LEFT + 1))],
        vec![status("No Name", 1, None)],
    ] {
        // A world each: the first refusal halts its journal, and all that follows is refused for that.
        let temp = TempDir::new("creature_statuses_refused");
        let WorldDb {
            mut client, writer, ..
        } = open_world(&temp, DbSettings::default());
        let done = client.call_blocking(Request::CommitTick(TickBatch {
            creatures: vec![puts(refused)],
            ..Default::default()
        }));
        assert!(matches!(done, Err(DbError::InvalidBatch(_))), "{done:?}");
        drop(client);
        writer.shutdown().unwrap();
    }
}

/// What one has from its parents is written once: no later row changes it, and it goes with its creature.
#[test]
fn the_traits_of_a_creature_are_those_of_its_birth() {
    let temp = TempDir::new("creature_traits");
    let WorldDb {
        mut client,
        loads,
        writer,
        ..
    } = open_world(&temp, DbSettings::default());
    let here = ChunkKey::main(ChunkPos::new(1, 0, 0)).unwrap();
    let read = |name: &str, value| StoredTrait {
        name: name.to_owned(),
        value,
    };
    let puts = |traits: Vec<StoredTrait>| CreatureWrite {
        key: CreatureKey::new(1).unwrap(),
        from: Vec::new(),
        now: Some((
            here,
            CreatureRecord {
                kind: "ns:walker".to_owned(),
                at: SubBlockPos::new(1, 2, 3),
                yaw: 0,
                born: 1,
                saved: 8,
                mother: None,
                became: 1,
                sooner: 0,
                home: None,
                gauges: Vec::new(),
                trusts: Vec::new(),
                statuses: Vec::new(),
                coat: Some(255),
                traits,
                data: None,
            },
        )),
    };
    let mut commit_then_read = |write| {
        let done = client.call_blocking(Request::CommitTick(TickBatch {
            creatures: vec![write],
            ..Default::default()
        }));
        assert!(matches!(done, Ok(Outcome::TickCommitted(_))), "{done:?}");
        let mut pending = loads.try_load_creatures(here).expect("queued");
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match pending.try_answer() {
                Ok(answer) => break answer.expect("read").creatures,
                Err(still) => pending = still,
            }
            assert!(Instant::now() < deadline, "no load answer");
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    let both = vec![read("calm", 850), read("woolly", 1300)];
    let born = commit_then_read(puts(both.clone()));
    assert_eq!((born[0].1.coat, &born[0].1.traits), (Some(255), &both));
    let later = commit_then_read(puts(vec![read("calm", 2000)]));
    assert_eq!(later[0].1.traits, both);
    let gone = CreatureWrite {
        key: CreatureKey::new(1).unwrap(),
        from: Vec::new(),
        now: None,
    };
    assert_eq!(commit_then_read(gone), []);
    assert_eq!(commit_then_read(puts(Vec::new()))[0].1.traits, []);
    drop(client);
    writer.shutdown().unwrap();
    for refused in [
        vec![read("calm", 1000); MAX_CREATURE_TRAITS + 1],
        vec![read("No Name", 1000)],
        vec![read("calm", 0)],
    ] {
        // A world each: the first refusal halts its journal, and all that follows is refused for that.
        let temp = TempDir::new("creature_traits_refused");
        let WorldDb {
            mut client, writer, ..
        } = open_world(&temp, DbSettings::default());
        let done = client.call_blocking(Request::CommitTick(TickBatch {
            creatures: vec![puts(refused)],
            ..Default::default()
        }));
        assert!(matches!(done, Err(DbError::InvalidBatch(_))), "{done:?}");
        drop(client);
        writer.shutdown().unwrap();
    }
}
