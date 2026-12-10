//! The writer thread and its queues: a round trip, a full queue that refuses without waiting,
//! start-up calls, shutdown that serves what is queued and flushes, failures nobody read.

use std::time::{Duration, Instant};

use super::*;
use crate::database::tests::{TempDir, block_on, row};

/// Generous: the writer runs on its own thread, the test only polls.
const DEADLINE: Duration = Duration::from_secs(30);

fn open(temp: &TempDir) -> WorldDb {
    WorldDb::open(&temp.db(), DbSettings::default()).unwrap()
}

/// Polls `client` (as the tick does, once per "tick") until a reply arrives.
fn next_reply(client: &mut DbClient) -> Reply {
    let deadline = Instant::now() + DEADLINE;
    loop {
        if let Some(reply) = client.try_recv().unwrap() {
            return reply;
        }
        assert!(Instant::now() < deadline, "no reply after {DEADLINE:?}");
        std::thread::sleep(Duration::from_millis(1));
    }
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
        Err(SendError::Closed(Request::Flush))
    ));
}

/// What was queued before the shutdown is served and committed, the WAL is folded into the
/// file, and the next open finds it.
#[test]
fn shutdown_serves_the_queued_requests_and_a_reopened_world_keeps_them() {
    let temp = TempDir::new("shutdown");
    let table = vec![row(0, "core:air"), row(1, "core:stone")];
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
        Err(SendError::Full(request)) => assert_eq!(request, set("x")),
        other => panic!("expected Full, got {other:?}"),
    }
    // A refused request takes no id and is not pending.
    assert_eq!(client.pending(), 2);
    drop(requests_rx);
    assert!(matches!(
        client.try_send(Request::Flush),
        Err(SendError::Closed(Request::Flush))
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
        .record_block_names_blocking(vec![row(0, "core:air")])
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
                Request::RecordBlockNames(vec![row(5, "core:x")]),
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
