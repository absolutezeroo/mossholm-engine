//! The writer thread and its two halves (ADR 0006 amendment of 2026-12-10, ADR 0024, INV-09).
//!
//! [`WorldDb::open`] starts a thread named `world-db` that owns a current-thread tokio
//! runtime and the [`Database`]. The server keeps two handles:
//!
//! - [`DbClient`], the tick side: [`DbClient::try_send`] queues a request on a bounded queue
//!   and returns at once (a full queue is a typed error, never a wait); the replies come back
//!   on a second bounded queue, drained with [`DbClient::try_recv`] once per tick. The
//!   `*_blocking` calls are for start-up only, before the app runs.
//! - [`WriterThread`], held by whoever runs the app: [`WriterThread::shutdown`] (or dropping
//!   it) after the app has returned closes the queues, lets the writer finish every request
//!   already queued, checkpoints the WAL into the file and joins the thread.
//!
//! The writer serves requests one at a time, in order, and runs a passive WAL checkpoint
//! every [`DbSettings::checkpoint_interval`].

mod load;

use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread::JoinHandle;

use async_channel::{Receiver, Sender, TryRecvError, TrySendError};
use game_protocol::ItemId;
use game_voxel::registry::BlockNameRow;
use tokio::time::{Instant, timeout_at};

use crate::creature::CreatureIndex;
use crate::database::{Database, OpenInfo, clock};
use crate::mod_data::ModEntry;
use crate::request::{Carried, Envelope, Renaming};
use crate::{
    ChunkKey, DbError, DbSettings, MetaKey, OpenError, Outcome, OwedChunk, RealmId, Reply, Request,
    RequestId, SendError,
};
pub(crate) use load::load_chunk;
pub use load::{
    ChunkLoads, ContainerLoadAnswer, CreatureLoadAnswer, LoadAnswer, LyingLoadAnswer,
    MAX_JOURNAL_ROWS, MAX_SURFACE_RECT_SIDE, PendingContainerLoad, PendingCreatureLoad,
    PendingLyingLoad, PendingPlayerLoad, PlayerLoadAnswer, PlayerLoads, PlayerLookup, SkyAnswer,
    StoredChunk, StoredPlayer, SurfaceAnswer, TryLoadError,
};
use load::{LoadQueues, LoadRequest};
#[cfg(any(test, feature = "test-support"))]
pub use load::{ManualPlayerLoad, ManualPlayerLoads, manual_player_loads};

#[cfg(test)]
mod tests;

/// Name of the writer thread (sqlx adds one worker thread per SQLite connection).
pub(crate) const WRITER_THREAD_NAME: &str = "world-db";

/// A world database just opened: its two halves and what opening found.
#[derive(Debug)]
pub struct WorldDb {
    pub client: DbClient,
    /// The chunk load queue, served beside the writer.
    pub loads: ChunkLoads,
    /// Player loads, on the same queue and readers.
    pub player_loads: PlayerLoads,
    pub writer: WriterThread,
    pub info: OpenInfo,
}

impl WorldDb {
    /// Starts the writer thread on the database at `path` (created if missing) and waits until
    /// it is open: PRAGMAs, integrity check, migrations. Start-up only (it blocks).
    pub fn open(path: &Path, settings: DbSettings) -> Result<Self, OpenError> {
        let capacity = settings.queue_capacity.max(1);
        let (requests, requests_rx) = async_channel::bounded::<Envelope>(capacity);
        let (replies_tx, replies) = async_channel::bounded::<Reply>(capacity);
        let (opened_tx, opened) = mpsc::sync_channel(1);
        let LoadQueues {
            client: loads,
            players: player_loads,
            requests: load_requests,
            requests_tx: loads_tx,
        } = LoadQueues::new(capacity);
        let thread = std::thread::Builder::new()
            .name(WRITER_THREAD_NAME.to_owned())
            .spawn({
                let path = path.to_owned();
                let replies_tx = replies_tx.clone();
                move || {
                    writer_main(
                        &path,
                        &settings,
                        &requests_rx,
                        &replies_tx,
                        &load_requests,
                        &opened_tx,
                    )
                }
            })
            .map_err(OpenError::Thread)?;
        match opened.recv() {
            Ok(Ok(info)) => Ok(Self {
                client: DbClient::new(requests.clone(), replies),
                loads,
                player_loads,
                writer: WriterThread {
                    thread: Some(thread),
                    requests,
                    replies: replies_tx,
                    loads: loads_tx,
                },
                info,
            }),
            Ok(Err(e)) => {
                // The thread returns right after reporting: no thread left behind.
                let _ = thread.join();
                Err(e)
            }
            Err(_) => {
                let _ = thread.join();
                Err(OpenError::ThreadGone {
                    path: PathBuf::from(path),
                })
            }
        }
    }
}

/// The tick's side of the world database: a bounded request queue and the reply queue. Send +
/// Sync, so the server keeps it in a resource. Never blocks, except the `*_blocking` start-up
/// calls.
#[derive(Debug)]
pub struct DbClient {
    requests: Sender<Envelope>,
    replies: Receiver<Reply>,
    next_id: u64,
    /// Requests queued by `try_send` whose reply `try_recv` has not returned yet.
    pending: usize,
    /// Requests `try_send` gave back because the queue was full (the writer behind).
    full_sends: u64,
}

impl DbClient {
    pub(crate) fn new(requests: Sender<Envelope>, replies: Receiver<Reply>) -> Self {
        Self {
            requests,
            replies,
            next_id: 0,
            pending: 0,
            full_sends: 0,
        }
    }

    /// Queues `request` without waiting. Its reply will carry the returned id. A full queue
    /// (the writer is behind) or a stopped writer gives the request back.
    pub fn try_send(&mut self, request: Request) -> Result<RequestId, SendError> {
        let id = RequestId(self.next_id);
        match self.requests.try_send(Envelope { id, request }) {
            Ok(()) => {
                self.next_id += 1;
                self.pending += 1;
                Ok(id)
            }
            Err(TrySendError::Full(envelope)) => {
                self.full_sends = self.full_sends.saturating_add(1);
                Err(SendError::Full(Box::new(envelope.request)))
            }
            Err(TrySendError::Closed(envelope)) => {
                Err(SendError::Closed(Box::new(envelope.request)))
            }
        }
    }

    /// The next reply, if one has arrived; never waits. [`DbError::Closed`] once the writer
    /// has stopped and every reply was read.
    pub fn try_recv(&mut self) -> Result<Option<Reply>, DbError> {
        match self.replies.try_recv() {
            Ok(reply) => {
                self.pending = self.pending.saturating_sub(1);
                Ok(Some(reply))
            }
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Closed) => Err(DbError::Closed),
        }
    }

    /// Requests sent and not answered yet (replies not read included).
    pub fn pending(&self) -> usize {
        self.pending
    }

    /// Requests refused because the queue was full, since this client was made: how often the
    /// writer fell behind the tick (the server's metrics, ADR 0030).
    pub fn full_sends(&self) -> u64 {
        self.full_sends
    }

    /// Sends `request` and waits for its reply. **Start-up only**, before the app runs (it
    /// blocks the calling thread), and only with no request pending: replies come back in
    /// order, and this one must not swallow another's.
    pub fn call_blocking(&mut self, request: Request) -> Result<Outcome, DbError> {
        if self.pending > 0 {
            return Err(DbError::Busy {
                pending: self.pending,
            });
        }
        let id = RequestId(self.next_id);
        self.requests
            .send_blocking(Envelope { id, request })
            .map_err(|_| DbError::Closed)?;
        self.next_id += 1;
        loop {
            let reply = self.replies.recv_blocking().map_err(|_| DbError::Closed)?;
            if reply.id == id {
                return reply.result;
            }
            // Unreachable with nothing pending; an older reply would be dropped here.
        }
    }

    /// The block name table, by id (start-up).
    pub fn block_names_blocking(&mut self) -> Result<Vec<BlockNameRow>, DbError> {
        match self.call_blocking(Request::BlockNames)? {
            Outcome::BlockNames(rows) => Ok(rows),
            other => Err(unexpected("BlockNames", &other)),
        }
    }

    /// Appends rows to the block name table, all or none (start-up).
    pub fn record_block_names_blocking(&mut self, rows: Vec<BlockNameRow>) -> Result<(), DbError> {
        match self.call_blocking(Request::RecordBlockNames(rows))? {
            Outcome::Recorded => Ok(()),
            other => Err(unexpected("Recorded", &other)),
        }
    }

    /// One `world_meta` value (start-up).
    pub fn meta_blocking(&mut self, key: MetaKey) -> Result<Option<String>, DbError> {
        match self.call_blocking(Request::GetMeta(key))? {
            Outcome::Meta(value) => Ok(value),
            other => Err(unexpected("Meta", &other)),
        }
    }

    /// The world's clock as it was last saved, in game ticks: 0 for a world that has none yet,
    /// [`DbError::Corrupt`] for a value no server writes (start-up).
    pub fn world_clock_blocking(&mut self) -> Result<u64, DbError> {
        clock::from_db(self.meta_blocking(MetaKey::WorldClock)?.as_deref())
    }

    /// The chunks with cells time changes that the last run left loaded are out of the loaded world
    /// since `at` of the world's clock (start-up, before anything is loaded).
    pub fn release_timed_blocking(&mut self, at: u64) -> Result<(), DbError> {
        match self.call_blocking(Request::ReleaseTimed { at })? {
            Outcome::ReleasedTimed => Ok(()),
            other => Err(unexpected("ReleasedTimed", &other)),
        }
    }

    /// What each stack carries that has one of `all` in it, each stack once (start-up).
    pub fn carrying_blocking(&mut self, all: Vec<Vec<u8>>) -> Result<Vec<Carried>, DbError> {
        match self.call_blocking(Request::Carrying(all))? {
            Outcome::Carrying(carried) => Ok(carried),
            other => Err(unexpected("Carrying", &other)),
        }
    }

    /// Writes names, and what carries some, otherwise, all or none: how many rows changed (start-up, before anything is
    /// read by its name).
    pub fn rename_blocking(&mut self, renaming: Renaming) -> Result<u64, DbError> {
        match self.call_blocking(Request::Rename(renaming))? {
            Outcome::Renamed(changed) => Ok(changed),
            other => Err(unexpected("Renamed", &other)),
        }
    }

    /// All that mods keep, by pack and key (start-up).
    pub fn mod_data_blocking(&mut self) -> Result<Vec<ModEntry>, DbError> {
        match self.call_blocking(Request::ModData)? {
            Outcome::ModData(entries) => Ok(entries),
            other => Err(unexpected("ModData", &other)),
        }
    }

    /// The chunks of `realm` where stacks lie, each once (start-up).
    pub fn lying_chunks_blocking(&mut self, realm: RealmId) -> Result<Vec<ChunkKey>, DbError> {
        match self.call_blocking(Request::LyingChunks(realm))? {
            Outcome::LyingChunks(chunks) => Ok(chunks),
            other => Err(unexpected("LyingChunks", &other)),
        }
    }

    /// What the blocks of `realm` that went are to leave still, each chunk once (start-up).
    pub fn owed_blocking(&mut self, realm: RealmId) -> Result<Vec<OwedChunk>, DbError> {
        match self.call_blocking(Request::Owed(realm))? {
            Outcome::Owed(chunks) => Ok(chunks),
            other => Err(unexpected("Owed", &other)),
        }
    }

    /// Where the creatures of `realm` are and the land there that was given its own, with the highest number given
    /// to one in any realm (start-up).
    pub fn creatures_blocking(&mut self, realm: RealmId) -> Result<CreatureIndex, DbError> {
        match self.call_blocking(Request::Creatures(realm))? {
            Outcome::Creatures(index) => Ok(index),
            other => Err(unexpected("Creatures", &other)),
        }
    }

    /// Reserves `count` item ids and answers the first (start-up).
    pub fn reserve_item_ids_blocking(&mut self, count: NonZeroU32) -> Result<ItemId, DbError> {
        match self.call_blocking(Request::ReserveItemIds { count })? {
            Outcome::ItemIds(first) => Ok(first),
            other => Err(unexpected("ItemIds", &other)),
        }
    }

    /// Sets one `world_meta` value (start-up).
    pub fn set_meta_blocking(&mut self, key: MetaKey, value: String) -> Result<(), DbError> {
        match self.call_blocking(Request::SetMeta { key, value })? {
            Outcome::MetaSet => Ok(()),
            other => Err(unexpected("MetaSet", &other)),
        }
    }
}

fn unexpected(expected: &'static str, found: &Outcome) -> DbError {
    DbError::UnexpectedOutcome {
        expected,
        found: found.name(),
    }
}

/// The writer thread, joined by [`WriterThread::shutdown`] or when dropped. Keep it out of
/// the app (in `main`, or with whoever joins the server thread): it is joined **after** the
/// app has returned, never in a system.
#[derive(Debug)]
#[must_use = "the writer thread is joined by `shutdown` (or when dropped)"]
pub struct WriterThread {
    thread: Option<JoinHandle<Result<(), DbError>>>,
    /// To close the queues: the writer then serves what is queued and stops.
    requests: Sender<Envelope>,
    replies: Sender<Reply>,
    /// To close the load queue: the readers serve the loads already queued, then stop before
    /// the last checkpoint; a load still waiting for room in the queue gets
    /// `DbError::Closed`.
    loads: Sender<LoadRequest>,
}

impl WriterThread {
    /// Closes the request queue (the writer still serves every request already in it), drops
    /// the replies nobody will read, checkpoints the WAL into the database file, closes the
    /// database and joins the thread. An error says what failed: a request whose failure the
    /// server could not read anymore ([`DbError::Unreported`]), the last checkpoint, a panic.
    pub fn shutdown(mut self) -> Result<(), DbError> {
        self.stop()
    }

    fn stop(&mut self) -> Result<(), DbError> {
        self.requests.close();
        self.loads.close();
        // Nobody reads replies after the app returned: a writer waiting for room in the reply
        // queue would never finish. (A load's reply channel holds its one answer: no wait.)
        self.replies.close();
        match self.thread.take() {
            None => Ok(()),
            Some(thread) => thread.join().unwrap_or(Err(DbError::Panicked)),
        }
    }
}

impl Drop for WriterThread {
    /// A start-up error after the database opened (`?` in `main`) still flushes and joins.
    fn drop(&mut self) {
        if let Err(e) = self.stop() {
            tracing::error!(error = %e, "world database closed with an error");
        }
    }
}

/// The thread: runtime, open (reported through `opened`), serve, close.
fn writer_main(
    path: &Path,
    settings: &DbSettings,
    requests: &Receiver<Envelope>,
    replies: &Sender<Reply>,
    load_requests: &Receiver<LoadRequest>,
    opened: &mpsc::SyncSender<Result<OpenInfo, OpenError>>,
) -> Result<(), DbError> {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            let _ = opened.send(Err(OpenError::Thread(e)));
            return Ok(());
        }
    };
    runtime.block_on(async {
        let (database, info) = match Database::open(path, settings).await {
            Ok(opened) => opened,
            Err(e) => {
                let _ = opened.send(Err(e));
                return Ok(());
            }
        };
        let mut readers = match load::start_readers(path, settings, load_requests).await {
            Ok(readers) => readers,
            Err(source) => {
                let _ = database.close().await;
                let _ = opened.send(Err(OpenError::Connect {
                    path: path.to_owned(),
                    source,
                }));
                return Ok(());
            }
        };
        let _ = opened.send(Ok(info));
        let unreported = serve(&database, settings, requests, replies).await;
        // The readers end once their queue is closed (shutdown): joined before the last
        // checkpoint, which would otherwise wait for them up to `busy_timeout`.
        while let Some(joined) = readers.join_next().await {
            if let Err(e) = joined {
                tracing::error!(error = %e, "world database: a reader panicked");
            }
        }
        // Loads left in the queue (only if every reader died early): dropping them drops
        // their reply senders, so their callers get `Closed` instead of waiting forever.
        while load_requests.try_recv().is_ok() {}
        let closed = database.close().await;
        closed?;
        match unreported {
            0 => Ok(()),
            n => Err(DbError::Unreported(n)),
        }
    })
}

/// Serves requests until the queue is closed and empty, with a passive checkpoint every
/// `checkpoint_interval` (also under a steady flow of requests). Returns how many requests
/// failed with nobody left to read the reply.
async fn serve(
    database: &Database,
    settings: &DbSettings,
    requests: &Receiver<Envelope>,
    replies: &Sender<Reply>,
) -> usize {
    let interval = settings.checkpoint_interval;
    let mut next_checkpoint = Instant::now() + interval;
    let mut unreported = 0;
    loop {
        match timeout_at(next_checkpoint, requests.recv()).await {
            // A closed queue still yields what was queued before `close`: this is the end.
            Ok(Err(_closed_and_empty)) => break,
            Ok(Ok(Envelope { id, request })) => {
                let result = database.handle(request).await;
                if let Err(e) = &result {
                    tracing::warn!(request = id.0, error = %e, "world database request failed");
                }
                let failed = result.is_err();
                if replies.send(Reply { id, result }).await.is_err() && failed {
                    unreported += 1;
                }
            }
            Err(_elapsed) => {}
        }
        if Instant::now() >= next_checkpoint {
            if let Err(e) = database.checkpoint().await {
                tracing::warn!(error = %e, "world database: periodic checkpoint failed");
            }
            next_checkpoint = Instant::now() + interval;
        }
    }
    unreported
}
