//! The writer thread and its queues: a round trip, a full queue that refuses without waiting,
//! start-up calls, shutdown that serves what is queued and flushes, failures nobody read.

use game_voxel::LocalPos;

use super::*;
use crate::test_support::{
    TempDir, block_on, key, next_reply, open_world, row, uniform_checkpoint,
};
use crate::{
    CellWrite, FluidRecord, FluidWrite, MAX_FLUID_NAME_LEN, MAX_WORK_NAME_LEN, TickBatch,
    WorkRecord, WorkWrite,
};

fn open(temp: &TempDir) -> WorldDb {
    open_world(temp, DbSettings::default())
}

fn set(value: &str) -> Request {
    Request::SetMeta {
        key: MetaKey::ContentHash,
        value: value.to_owned(),
    }
}

#[test]
fn a_request_round_trips_through_the_writer_thread() {
    let temp = TempDir::new("round-trip");
    let WorldDb {
        mut client,
        writer,
        info,
        ..
    } = open(&temp);
    assert!(info.created);
    let first = client.try_send(set("hash")).unwrap();
    let second = client
        .try_send(Request::GetMeta(MetaKey::ContentHash))
        .unwrap();
    assert_eq!(client.pending(), 2);
    let reply = next_reply(&mut client);
    assert_eq!(reply.id, first);
    assert_eq!(reply.result.unwrap(), Outcome::MetaSet);
    // In order: the read sees the write sent before it.
    let reply = next_reply(&mut client);
    assert_eq!(reply.id, second);
    assert_eq!(
        reply.result.unwrap(),
        Outcome::Meta(Some("hash".to_owned()))
    );
    assert_eq!(client.pending(), 0);
    writer.shutdown().unwrap();
    // The thread is gone: the queues are closed.
    assert!(matches!(client.try_recv(), Err(DbError::Closed)));
    assert!(matches!(
        client.try_send(Request::Flush),
        Err(SendError::Closed(request)) if *request == Request::Flush
    ));
}

/// What was queued before the shutdown is served and committed, the WAL is folded into the
/// file, and the next open finds it.
#[test]
fn shutdown_serves_the_queued_requests_and_a_reopened_world_keeps_them() {
    let temp = TempDir::new("shutdown");
    let table = vec![row(0, "mossholm:air"), row(1, "mossholm:stone")];
    let WorldDb {
        mut client, writer, ..
    } = open(&temp);
    client
        .try_send(Request::RecordBlockNames(table.clone()))
        .unwrap();
    client.try_send(set("kept")).unwrap();
    // Neither reply is read: the server is gone.
    drop(client);
    writer.shutdown().unwrap();
    let wal = temp.0.join("world.sqlite-wal");
    assert!(
        fs_len(&wal).is_none_or(|len| len == 0),
        "the WAL still holds {:?} bytes",
        fs_len(&wal)
    );

    let WorldDb {
        mut client,
        writer,
        info,
        ..
    } = open(&temp);
    assert!(!info.created);
    assert_eq!(client.block_names_blocking().unwrap(), table);
    assert_eq!(
        client.meta_blocking(MetaKey::ContentHash).unwrap(),
        Some("kept".to_owned())
    );
    writer.shutdown().unwrap();
}

fn fs_len(path: &Path) -> Option<u64> {
    std::fs::metadata(path).ok().map(|metadata| metadata.len())
}

/// INV-09: a full queue is a typed error at once, the request given back; never a wait.
#[test]
fn a_full_queue_refuses_without_waiting() {
    // No writer at all: nothing ever drains the queue.
    let (requests, requests_rx) = async_channel::bounded(2);
    let (_replies_tx, replies) = async_channel::bounded(2);
    let mut client = DbClient::new(requests, replies);
    assert_eq!(client.try_send(Request::Flush).unwrap(), RequestId(0));
    assert_eq!(client.try_send(Request::BlockNames).unwrap(), RequestId(1));
    match client.try_send(set("x")) {
        Err(SendError::Full(request)) => assert_eq!(*request, set("x")),
        other => panic!("expected Full, got {other:?}"),
    }
    // A refused request takes no id and is not pending, but it is counted.
    assert_eq!(client.pending(), 2);
    assert_eq!(client.full_sends(), 1);
    drop(requests_rx);
    assert!(matches!(
        client.try_send(Request::Flush),
        Err(SendError::Closed(request)) if *request == Request::Flush
    ));
    assert!(matches!(client.try_recv(), Ok(None)));
}

#[test]
fn a_blocking_call_refuses_while_a_request_is_pending() {
    let temp = TempDir::new("busy");
    let WorldDb {
        mut client, writer, ..
    } = open(&temp);
    client.try_send(Request::Flush).unwrap();
    assert!(matches!(
        client.call_blocking(Request::BlockNames),
        Err(DbError::Busy { pending: 1 })
    ));
    assert_eq!(next_reply(&mut client).result.unwrap(), Outcome::Flushed);
    assert_eq!(client.block_names_blocking().unwrap(), Vec::new());
    // The typed helpers check the kind of answer.
    client
        .record_block_names_blocking(vec![row(0, "mossholm:air")])
        .unwrap();
    client
        .set_meta_blocking(MetaKey::ContentHash, "h".to_owned())
        .unwrap();
    writer.shutdown().unwrap();
}

/// A request that fails after the server stopped reading replies is counted, so that
/// shutdown reports it instead of losing it.
#[test]
fn a_failure_nobody_read_is_reported_by_the_writer() {
    let temp = TempDir::new("unreported");
    block_on(async {
        let (database, _) = Database::open(&temp.db(), &DbSettings::default())
            .await
            .unwrap();
        let (requests, requests_rx) = async_channel::bounded(4);
        let (replies, replies_rx) = async_channel::bounded(4);
        drop(replies_rx);
        let envelope = |id, request| Envelope {
            id: RequestId(id),
            request,
        };
        // Skips id 0: refused. Then one that succeeds: not counted.
        requests
            .try_send(envelope(
                0,
                Request::RecordBlockNames(vec![row(5, "mossholm:x")]),
            ))
            .unwrap();
        requests.try_send(envelope(1, Request::Flush)).unwrap();
        requests.close();
        let unreported = serve(&database, &DbSettings::default(), &requests_rx, &replies).await;
        assert_eq!(unreported, 1);
        database.close().await.unwrap();
    });
}

#[test]
fn a_damaged_file_stops_the_open_with_its_path() {
    let temp = TempDir::new("open-error");
    std::fs::write(temp.db(), vec![0x5A_u8; 4_096]).unwrap();
    let error = WorldDb::open(&temp.db(), DbSettings::default()).unwrap_err();
    assert!(
        error.to_string().contains("world.sqlite"),
        "the error names the file: {error}"
    );
}

/// What a block keeps is written in the tick's batch, over what it had, read with its chunk and
/// deleted alone.
#[test]
fn the_data_of_a_cell_round_trips_with_its_chunk() {
    let temp = TempDir::new("cell-data");
    let WorldDb {
        mut client,
        loads,
        writer,
        ..
    } = open(&temp);
    let at = LocalPos::from_index(2).unwrap();
    let write = |revision, data: Option<Vec<u8>>| {
        Request::CommitTick(TickBatch {
            checkpoints: vec![uniform_checkpoint(key(1), revision, 1)],
            data: vec![CellWrite {
                chunk: key(1),
                local: at,
                data,
            }],
            ..TickBatch::default()
        })
    };
    for (revision, data) in [(1, Some(vec![1])), (2, Some(vec![2, 3])), (3, None)] {
        client.try_send(write(revision, data.clone())).unwrap();
        let reply = next_reply(&mut client);
        assert!(
            matches!(reply.result, Ok(Outcome::TickCommitted(_))),
            "{reply:?}"
        );
        let chunk = loads.load_blocking(key(1)).unwrap().unwrap();
        let expected: Vec<_> = data.into_iter().map(|data| (at, data)).collect();
        assert_eq!(chunk.data.cells, expected);
        assert_eq!(chunk.data.unreadable, 0);
    }
    writer.shutdown().unwrap();
}

/// What a block is at is written in the tick's batch, over what it was at, read with its chunk and deleted
/// alone; a batch that names a cell twice, or a recipe by too long a name, is refused whole.
#[test]
fn the_work_of_a_cell_round_trips_with_its_chunk() {
    let temp = TempDir::new("block-work");
    let WorldDb {
        mut client,
        loads,
        writer,
        ..
    } = open(&temp);
    let at = LocalPos::from_index(2).unwrap();
    let write = |work: Option<WorkRecord>| WorkWrite {
        chunk: key(1),
        local: at,
        work,
    };
    let batch = |revision, work| {
        Request::CommitTick(TickBatch {
            checkpoints: vec![uniform_checkpoint(key(1), revision, 1)],
            work,
            ..TickBatch::default()
        })
    };
    let made = |recipe: String, done| WorkRecord {
        recipe,
        done,
        burning: 7,
        burns: u32::MAX,
        at: 1 << 40,
    };
    let stages = [
        Some(made("ns:made".to_owned(), 0)),
        Some(made("é".repeat(MAX_WORK_NAME_LEN / 2), u64::from(u32::MAX))),
        Some(WorkRecord::default()),
        None,
    ];
    for (revision, work) in (1..).zip(stages) {
        client
            .try_send(batch(revision, vec![write(work.clone())]))
            .unwrap();
        let reply = next_reply(&mut client);
        assert!(
            matches!(reply.result, Ok(Outcome::TickCommitted(_))),
            "{reply:?}"
        );
        let chunk = loads.load_blocking(key(1)).unwrap().unwrap();
        let expected: Vec<_> = work.into_iter().map(|work| (at, work)).collect();
        assert_eq!(chunk.work.cells, expected);
        assert_eq!(chunk.work.unreadable, 0);
    }
    writer.shutdown().unwrap();
    let long = "a".repeat(MAX_WORK_NAME_LEN + 1);
    for refused in [
        vec![write(None), write(None)],
        vec![write(Some(made(long, 0)))],
    ] {
        // A world each: the first refusal halts its journal, and all that follows is refused.
        let temp = TempDir::new("block-work-refused");
        let WorldDb {
            mut client, writer, ..
        } = open(&temp);
        client.try_send(batch(1, refused)).unwrap();
        let reply = next_reply(&mut client);
        assert!(
            matches!(reply.result, Err(DbError::InvalidBatch(_))),
            "{reply:?}"
        );
        writer.shutdown().unwrap();
    }
}

/// The fluid a block holds is written in the tick's batch, over what it held, read with its chunk and deleted
/// alone; a batch that names a cell twice, or a fluid by no name or too long a one, is refused whole.
#[test]
fn the_fluid_of_a_cell_round_trips_with_its_chunk() {
    let temp = TempDir::new("block-fluid");
    let WorldDb {
        mut client,
        loads,
        writer,
        ..
    } = open(&temp);
    let at = LocalPos::from_index(2).unwrap();
    let write = |held: Option<FluidRecord>| FluidWrite {
        chunk: key(1),
        local: at,
        held,
    };
    let batch = |revision, fluids| {
        Request::CommitTick(TickBatch {
            checkpoints: vec![uniform_checkpoint(key(1), revision, 1)],
            fluids,
            ..TickBatch::default()
        })
    };
    let of = |fluid: String, amount: u32| FluidRecord {
        fluid,
        amount: amount.try_into().unwrap(),
    };
    let stages = [
        Some(of("ns:flows".to_owned(), 1)),
        Some(of("é".repeat(MAX_FLUID_NAME_LEN / 2), u32::MAX)),
        None,
    ];
    for (revision, held) in (1..).zip(stages) {
        client
            .try_send(batch(revision, vec![write(held.clone())]))
            .unwrap();
        let reply = next_reply(&mut client);
        assert!(
            matches!(reply.result, Ok(Outcome::TickCommitted(_))),
            "{reply:?}"
        );
        let chunk = loads.load_blocking(key(1)).unwrap().unwrap();
        let expected: Vec<_> = held.into_iter().map(|held| (at, held)).collect();
        assert_eq!(chunk.held.cells, expected);
        assert_eq!(chunk.held.unreadable, 0);
    }
    writer.shutdown().unwrap();
    let long = "a".repeat(MAX_FLUID_NAME_LEN + 1);
    for refused in [
        vec![write(None), write(None)],
        vec![write(Some(of(long, 1)))],
        vec![write(Some(of(String::new(), 1)))],
    ] {
        // A world each: the first refusal halts its journal, and all that follows is refused.
        let temp = TempDir::new("block-fluid-refused");
        let WorldDb {
            mut client, writer, ..
        } = open(&temp);
        client.try_send(batch(1, refused)).unwrap();
        let reply = next_reply(&mut client);
        assert!(
            matches!(reply.result, Err(DbError::InvalidBatch(_))),
            "{reply:?}"
        );
        writer.shutdown().unwrap();
    }
}
