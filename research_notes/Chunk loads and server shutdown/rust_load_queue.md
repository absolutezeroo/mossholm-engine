# A concurrent, prioritised chunk-load path beside the single-writer SQLite thread (sqlx 0.9.1, tokio 1.54.1, S4b-3)

Scope: the read path of step S4b-3 (`reports/Chunk persistence S4b.md`), as of December 2026. Facts already
established in `research_notes/Chunk persistence S4b/sqlite_chunk_throughput.md` (one OS thread per sqlx SQLite
connection, WAL snapshot at read-transaction start, `carray` unusable, `cache_size` on readers, checkpoint starvation)
are not repeated; this note adds what the sources show about **how** to build the queue.

Method: the sqlx-core 0.9.1, sqlx-sqlite 0.9.1, tokio 1.54.1 and async-channel 2.5.0 sources were read in the local
cargo registry (`~/.cargo/registry/src/*/`; these are the exact versions in `Cargo.lock`: tokio 1.54.1, flume 0.12.0
inside sqlx). Links below point at the same files on docs.rs. Nothing was built or run. Tags: **[primary]** = read in
source or official doc; **[secondary]**; **[inference]**; **[unverified]**.

Repository facts used (read in this session) [primary, repo]: `writer.rs` runs `serve()` as the `block_on` future of
a current-thread runtime (`rt`, `time` features only), receiving `Envelope`s from an `async_channel::bounded` and
awaiting `database.handle(request)` to completion before the next one; replies go back on a second
`async_channel::bounded` drained by `drain_replies` in `First` (`game_server/src/world/database.rs`). `database.rs`
holds a writer `SqlitePool` (max 1, never recycled) and a reader `SqlitePool` (`max_connections(read_connections)`,
all other pool options at defaults, `read_only(true)`); `block_names` and `meta` read through `&self.reader`.
`generation.rs` already implements the tick-side pattern this note recommends for loads: per-tick and in-flight caps,
nearest-first merge of every stream's wanted chunks (deterministic sort + dedup), `cancel_unwanted`, and "a result
never replaces a loaded chunk". tokio-util is **not** in `Cargo.lock` (so `CancellationToken` would be a new
dependency); tokio's `sync` feature is not enabled in `game_persistence`.

## 1. sqlx 0.9.1 SQLite internals: workers, pool hand-out, parallelism on a current-thread runtime, timeouts, statement cache, read-only, snapshot length

### Takeaway
N futures on a current-thread runtime, each driving a **different** SQLite connection, really execute in parallel:
the runtime thread only moves commands and rows over flume channels, and each connection's SQLite work runs on its
own worker thread. But going through `&SqlitePool` for every query costs an `acquire` (plus a `ping` round trip by
default) and a spawned `return_to_pool` task that pings again, and a reader task that keeps a pooled connection
starves every other user of that pool until `acquire_timeout` (30 s). The clean shape is **one dedicated connection
per reader task**, held for the task's life. A single `fetch_optional`/`fetch_all` outside a transaction is its own
read transaction that ends when the worker resets the statement; blob + journal in one snapshot needs either an
explicit deferred `BEGIN` or a single statement.

### Cited Findings
- Each connection gets a dedicated `std::thread` (named by `thread_name`) that owns the `sqlite3` handle and loops
  over a `flume::bounded(command_channel_size)` receiver of `Command`s; a source comment keeps "a thread pool per pool
  of SQLite3 connections" as a low-priority TODO. — [sqlx-sqlite 0.9.1 worker.rs](https://docs.rs/crate/sqlx-sqlite/0.9.1/source/src/connection/worker.rs) [primary]
- `execute` creates a per-query `flume::bounded(chan_size)` row channel and sends `Command::Execute` with
  `send_async(...).await`; the worker sends each row with the **blocking** `tx.send(res)` and stops when the receiver
  is gone or after `limit` rows (then `drop(iter)`). — [worker.rs](https://docs.rs/crate/sqlx-sqlite/0.9.1/source/src/connection/worker.rs) [primary]
- Dropping the row iterator resets the statement (`impl Drop for ExecuteIter { self.statement.reset().ok(); }`). —
  [execute.rs](https://docs.rs/crate/sqlx-sqlite/0.9.1/source/src/connection/execute.rs) [primary]
- `fetch_optional` on a `SqliteConnection` passes `limit: Some(1)`; `fetch_many` (hence `fetch`/`fetch_all`) passes
  `None`. Statement caching applies only when `query.persistent() && arguments.is_some()`: a query **without bound
  arguments is never cached**. — [sqlx-sqlite 0.9.1 connection/executor.rs](https://docs.rs/crate/sqlx-sqlite/0.9.1/source/src/connection/executor.rs) [primary]
- Defaults: `command_channel_size: 50`, `row_channel_size: 50`, `statement_cache_capacity: 100` ("The default cache
  capacity is 100 statements"), `busy_timeout` 5 s. `row_buffer_size`: "If the calling task cannot keep up,
  backpressure will be applied to the worker thread". — [sqlx-sqlite 0.9.1 options/mod.rs](https://docs.rs/crate/sqlx-sqlite/0.9.1/source/src/options/mod.rs) [primary]
  (closes the "defaults not documented" gap of the S4b throughput note.)
- The statement cache lives in the worker's `ConnectionState` (`conn.statements`), i.e. **per connection**;
  `ClearCache` clears it; it is dropped with the connection. — [worker.rs](https://docs.rs/crate/sqlx-sqlite/0.9.1/source/src/connection/worker.rs), [connection/mod.rs](https://docs.rs/crate/sqlx-sqlite/0.9.1/source/src/connection/mod.rs) [primary]
- `read_only(true)` sets `SQLITE_OPEN_READONLY` (instead of `READWRITE`/`CREATE`); `immutable(true)` adds the
  `immutable=true` URI parameter, documented as "SQLite assumes the database file _cannot_ be modified ... disables
  locking and change detection ... can produce incorrect query results or errors if the file _does_ change". —
  [establish.rs](https://docs.rs/crate/sqlx-sqlite/0.9.1/source/src/connection/establish.rs), [options/mod.rs](https://docs.rs/crate/sqlx-sqlite/0.9.1/source/src/options/mod.rs) [primary]
- `busy_timeout` is applied with `sqlite3_busy_timeout` at establish time, i.e. busy waits happen inside
  `sqlite3_step` on the connection's worker thread. — [establish.rs](https://docs.rs/crate/sqlx-sqlite/0.9.1/source/src/connection/establish.rs) [primary; "on the worker thread" is inference from where the handle lives]
- `ConnectOptions::connect` for SQLite = `SqliteConnection::establish` + one `execute` of the PRAGMA string (+
  collations); usable without any pool. — [options/connect.rs](https://docs.rs/crate/sqlx-sqlite/0.9.1/source/src/options/connect.rs) [primary]
- Pool executor: `fetch_optional` on `&Pool` is `pool.acquire().await?.fetch_optional(query)`; the `PoolConnection`
  is dropped right after. — [sqlx-core 0.9.1 pool/executor.rs](https://docs.rs/crate/sqlx-core/0.9.1/source/src/pool/executor.rs) [primary]
- `acquire`: under `timeout(acquire_timeout)`, take a semaphore permit (fair by default), pop an idle connection from
  a `crossbeam_queue::ArrayQueue`, then `check_idle_conn`, which **pings the worker if `test_before_acquire`** (default
  `true`); if no idle connection, open a new one up to `max_connections`; a comment notes that in a current-thread
  runtime it must `yield_now()` "to let any spawned return_to_pool() tasks execute". Timeout error:
  `Error::PoolTimedOut`. Defaults: `acquire_timeout` 30 s, `idle_timeout` 10 min, `max_lifetime` 30 min,
  `min_connections` 0, `test_before_acquire` true, `fair` true. — [pool/inner.rs](https://docs.rs/crate/sqlx-core/0.9.1/source/src/pool/inner.rs), [pool/options.rs](https://docs.rs/crate/sqlx-core/0.9.1/source/src/pool/options.rs) [primary]
- `impl Drop for PoolConnection` **spawns** `return_to_pool()` (via `crate::rt::spawn`); that task closes the
  connection if beyond `max_lifetime`, runs `after_release`, then **pings** the worker ("test the connection
  on-release") before pushing it back to the idle queue. — [pool/connection.rs](https://docs.rs/crate/sqlx-core/0.9.1/source/src/pool/connection.rs) [primary]
- `PoolConnection::detach()` takes the raw connection out of the pool. `Pool::close()` "will first close any idle
  connections ... then wait for all checked-out connections to be returned or closed" (it acquires all
  `max_connections` permits). — [pool/connection.rs](https://docs.rs/crate/sqlx-core/0.9.1/source/src/pool/connection.rs), [pool/mod.rs](https://docs.rs/crate/sqlx-core/0.9.1/source/src/pool/mod.rs), [pool/inner.rs](https://docs.rs/crate/sqlx-core/0.9.1/source/src/pool/inner.rs) [primary]
- `Connection::begin()` sends `BEGIN` (depth 0), i.e. a **deferred** transaction; `begin`/`commit`/`rollback` use a
  rendezvous oneshot (the worker blocks until the caller acks); dropping an uncommitted `Transaction` only queues
  `Command::Rollback { tx: None }` (fire-and-forget). — [sqlx-core transaction.rs](https://docs.rs/crate/sqlx-core/0.9.1/source/src/transaction.rs), [worker.rs](https://docs.rs/crate/sqlx-sqlite/0.9.1/source/src/connection/worker.rs) [primary]
- SQLite: "An implicit transaction ... is committed automatically when the last active statement finishes", and "A
  statement finishes when its last cursor closes, which is guaranteed to happen when the prepared statement is reset
  or finalized"; "DEFERRED means that the transaction does not actually start until the database is first
  accessed"; "If the first statement after BEGIN DEFERRED is a SELECT, then a read transaction is started"; while
  it is active the reader "will continue to see an historic snapshot". — [SQLite transactions](https://www.sqlite.org/lang_transaction.html) [primary]

### Inferences
- **Parallelism is real** [inference from the worker design]: a reader future's only work on the `world-db` thread
  is `send_async` of a command and polling a flume receiver; the `sqlite3_step` calls, page I/O and busy waits run on
  that connection's worker thread. So two reader tasks plus the writer task on one current-thread runtime give three
  SQLite operations in flight at once. The runtime thread becomes the bottleneck only if something on it does CPU
  work (zstd decode, big allocations) — keep decoding on the tick-spawned tasks, as the S4b report already plans.
- **Do not run loads through `&SqlitePool`** [inference from pool/executor.rs + connection.rs]: per query that is
  acquire + ping (`test_before_acquire`) + execute + a spawned `return_to_pool` + ping = three worker round trips and
  one extra task instead of one round trip. Either set `test_before_acquire(false)` and accept the release ping, or
  (better) give each reader task its own connection for its whole life.
- **Holding pooled connections starves the pool** [inference]: if N reader tasks each keep a `PoolConnection` from a
  pool of `max_connections = N`, today's `block_names()` and `meta()` (which read through `&self.reader`) wait
  `acquire_timeout` (30 s) and fail with `PoolTimedOut`; and `Pool::close()` in `Database::close` waits until the
  tasks drop their connections. Hence: readers own **dedicated** connections (`reader_options(..).connect().await`,
  or `pool.acquire().await?.detach()`), and the serial `serve()` reads (`BlockNames`, `GetMeta`) move to the writer
  connection (they are start-up only, and reading on the writer keeps the "a request sees what the ones before it
  committed" rule trivially true) — or the reader pool keeps one extra connection for them.
- **Recycling**: a dedicated connection is never subject to `idle_timeout`/`max_lifetime`, so its statement cache and
  `cache_size` stay warm for the run (the same choice `database.rs` already made for the writer) [inference].
- **Snapshot length without an explicit transaction** [inference from worker.rs + execute.rs + SQLite doc]: with
  `fetch_optional` the worker stops after the first row and drops the iterator, which resets the statement, so the
  implicit read transaction lasts exactly one step. With `fetch_all` it lasts until the last row is pushed into the
  50-slot row channel: if the result has more than `row_buffer_size` rows **and** the runtime thread is slow to drain
  them, the worker blocks in `tx.send` with the statement still open, i.e. the snapshot (and the WAL end mark that
  blocks checkpoint progress) stays held. Keep a load statement's row count under `row_buffer_size`, or raise
  `row_buffer_size` on readers (a setting, e.g. 256), and never `.await` anything else while a stream is open.
- **Blob + journal in one snapshot** [inference]: two autocommit statements are two snapshots, and a tick commit
  that checkpoints the chunk (new blob + `DELETE FROM chunk_edits`) between them yields "old blob + no journal" =
  silently lost edits (exactly the S4b hazard). Two correct options:
  (a) `let mut tx = conn.begin().await?;` → blob `fetch_*(&mut *tx)` → journal `fetch_all(&mut *tx)` →
  `tx.commit().await?`: deferred `BEGIN`, snapshot fixed at the first SELECT, 4 worker round trips (two of them
  rendezvous); on a read-only connection `COMMIT` just ends the read transaction.
  (b) one compound statement (`SELECT ... FROM chunk ... UNION ALL SELECT ... FROM chunk_edits ...` with a
  discriminator column): one round trip, the snapshot is the statement's own implicit transaction, nothing can be held
  open across an unrelated `.await`; costs awkward row decoding (`Option` columns).
  Prefer (a) for readability; it is still a microsecond-scale transaction because the task awaits only the queries.
- **`immutable` must never be set** on the readers (the file changes under them by design); `read_only(true)` is
  right and is already set [inference from the doc text above].
- **`busy_timeout` on readers**: in WAL a reader is normally never busy; the cases where it could be (recovery after a
  crash, the TRUNCATE checkpoint at shutdown) block only the reader's worker thread, not the runtime [inference].

### Gaps
- No measurement of sqlx 0.9.1's per-round-trip latency (flume hop + wake of a parked current-thread runtime) was
  found; S4b-10's bench should time `fetch_optional` on a held connection vs through `&SqlitePool`.
- A web search for reports of `PoolTimedOut` with SQLite on current-thread runtimes found only an unrelated SeaORM
  nested-runtime thread ([users.rust-lang.org](https://users.rust-lang.org/t/sqlx-connection-pool-timeout-issue-with-tokio/123892), secondary); the starvation case above is inferred from the source, not reported.

## 2. Runtime shape: reader tasks and writer on one current-thread runtime, or separate threads

### Takeaway
Keep **one** `world-db` thread and its current-thread runtime. Spawn `read_connections` reader tasks in a `JoinSet`
before entering `serve()`; leave `serve()` as the `block_on` future (it is effectively "the writer task"). A long
`BEGIN IMMEDIATE` transaction, a slow commit fsync or a `wal_checkpoint(PASSIVE)` blocks only the writer's worker
thread; reader tasks keep being polled whenever `serve()` is awaiting. A second thread/runtime for reads buys nothing
unless something CPU-heavy runs on the runtime thread, which the design forbids.

### Cited Findings
- tokio `Runtime::block_on`, current-thread scheduler: "Any spawned tasks will be suspended after `block_on` returns.
  Calling `block_on` again will resume previously spawned tasks" — i.e. spawned tasks run on this thread while the
  `block_on` future is pending. — [tokio 1.54.1 runtime/runtime.rs](https://docs.rs/crate/tokio/1.54.1/source/src/runtime/runtime.rs) [primary]
- `JoinSet`: "When the `JoinSet` is dropped, all tasks in the `JoinSet` are immediately aborted"; `abort_all`,
  `join_next`, `shutdown` exist (feature `rt`, already enabled). — [tokio 1.54.1 task/join_set.rs](https://docs.rs/crate/tokio/1.54.1/source/src/task/join_set.rs) [primary]
- `PASSIVE` checkpoint: "without waiting for any database readers or writers to finish ... The busy-handler callback
  is never invoked"; `FULL`/`RESTART` "do not impede readers" (new readers continue unimpeded) but wait for readers
  to move to the latest snapshot / off the WAL; `TRUNCATE` = `RESTART` + truncation. — [sqlite3_wal_checkpoint_v2](https://www.sqlite.org/c3ref/wal_checkpoint_v2.html) [primary]
- `Pool::close()` waits for checked-out connections (see §1). — [pool/mod.rs](https://docs.rs/crate/sqlx-core/0.9.1/source/src/pool/mod.rs) [primary]

### Inferences
- **Why one runtime is enough** [inference]: everything the runtime thread does per load is two channel operations
  and a wake-up; every blocking thing (SQLite I/O, busy waits, fsync, checkpoints) is on a worker thread. The writer's
  `serve()` awaits at every statement, every `replies.send`, every `timeout_at`, so reader tasks interleave at
  statement granularity even during a long tick transaction. A separate thread for reads would add a second
  shutdown/join path and a second runtime for no measured gain; revisit only if the S4b-10 bench shows the `world-db`
  thread saturated.
- **What must never happen on the runtime thread** [inference]: synchronous blocking calls (`send_blocking`,
  `recv_blocking`, `std::sync::mpsc::recv`, `futures::executor::block_on`), zstd work, building multi-MB buffers. Any
  of them stalls the writer *and* all readers at once. Note sqlx itself calls a sync `flume::Sender::send` in
  `start_rollback` (a dropped `Transaction`) and `shutdown`; it only blocks if a worker's 50-slot command channel is
  full, which cannot happen with one in-flight query per connection.
- **Shutdown order** [inference from §1 and the checkpoint doc]: (1) `WriterThread::stop` closes the load queue as
  well as the request queue; (2) reader tasks see `recv()` return `Err` once the queue is closed **and empty**
  (async-channel keeps queued messages after `close`), finish, and drop their connections (or call `close().await`
  on them so the worker threads are joined); (3) `serve()` returns; (4) `readers.join_next()` until empty (or
  `JoinSet::shutdown().await`, which aborts: acceptable for loads, since a dropped in-flight query only drops the row
  receiver and the worker resets the statement); (5) `Database::close` runs `wal_checkpoint(TRUNCATE)`, which would
  otherwise wait `busy_timeout` for a reader still inside a read transaction. To make (2) fast, a reader can skip
  queued loads once a `closing` flag (an `Arc<AtomicBool>` set by `stop`) is set instead of querying them.
- **Concrete shape** (sketch, names illustrative) [inference]:

  ```rust
  // world-db thread, inside runtime.block_on(async { ... })
  let (database, info) = Database::open(path, settings).await?;      // writer pool only (+ start-up reads)
  let mut readers = tokio::task::JoinSet::new();
  for i in 0..settings.read_connections.max(1) {
      let conn = reader_options(path, settings).connect().await?;   // dedicated SqliteConnection
      readers.spawn(serve_loads(conn, loads_rx.clone(), load_replies_tx.clone()));
  }
  let unreported = serve(&database, settings, requests, replies).await; // unchanged writer loop
  while let Some(joined) = readers.join_next().await { /* log a panicked reader */ }
  database.close().await?;

  async fn serve_loads(mut conn: SqliteConnection, loads: Receiver<LoadEnvelope>, out: Sender<LoadReply>) {
      while let Ok(LoadEnvelope { ticket, keys, cancelled }) = loads.recv().await {
          if cancelled.load(Ordering::Relaxed) { continue; }        // or `reply.is_closed()`, see §3
          let result = load_batch(&mut conn, &keys).await;         // BEGIN; blobs; journal; COMMIT
          if out.send(LoadReply { ticket, result }).await.is_err() { break; }
      }
      let _ = conn.close().await;                                  // joins the worker thread
  }
  ```

  `tokio::spawn`/`JoinSet::spawn` require `Send + 'static` futures even on a current-thread runtime, so the task owns
  its connection and channel clones (no borrow of `Database`); `SqliteConnection` is `Send` [inference; `spawn_local`
  would need a `LocalSet`].

### Gaps
- tokio's current-thread scheduler fairness between the `block_on` future and spawned tasks (`event_interval`,
  `global_queue_interval`) was not re-read; it only matters if a task fails to yield, which none of these do.

## 3. Queue design from a sync Bevy tick: channel type, priority, dedup, cancellation, backpressure

### Takeaway
Use a **second `async_channel::bounded`** (already a dependency) for loads: `try_send` is a plain sync call, and its
`Receiver` is clonable (MPMC), so the N reader tasks share one queue and the idlest takes the next job. Do priority,
dedup and cancellation **on the tick side**, exactly like `spawn_generation`: each tick, merge every stream's wanted
chunks nearest-first, skip those loaded / pending-save / acquiring, and send only up to a bounded in-flight window.
The queue then never holds more than one window, so FIFO inside it is priority enough. Cancel with a per-load flag the
reader checks before querying (or a per-load reply channel whose closure is the cancellation); a full queue is
`SendError::Full`, the chunk stays wanted and is retried next tick.

### Cited Findings
- async-channel 2.5.0: "An async multi-producer multi-consumer channel, where each message can be received by only
  one of all existing consumers"; "Both sides are cloneable"; `Sender::try_send` is a non-async `fn`; `close()`,
  `len()`, `is_full()`, `is_closed()`, `receiver_count()` exist. — [async-channel 2.5.0 lib.rs](https://docs.rs/crate/async-channel/2.5.0/source/src/lib.rs) [primary]
- tokio mpsc is "A multi-producer, single-consumer queue" (its `Receiver` cannot be shared by N reader tasks without
  a `Mutex`); `Sender::try_send` is a non-async `fn` usable from sync code; `Sender::blocking_send` "panics if called
  within an asynchronous execution context". — [tokio 1.54.1 sync/mpsc/mod.rs](https://docs.rs/crate/tokio/1.54.1/source/src/sync/mpsc/mod.rs), [bounded.rs](https://docs.rs/crate/tokio/1.54.1/source/src/sync/mpsc/bounded.rs) [primary]
- tokio `Notify`: `notify_one()` "sets a permit if there currently are no available" waiters; "only a **single**
  permit is stored" — the building block for a hand-made `Mutex<BinaryHeap>` + `Notify` priority queue. —
  [tokio 1.54.1 sync/notify.rs](https://docs.rs/crate/tokio/1.54.1/source/src/sync/notify.rs) [primary]
- tokio `oneshot`: `Sender::is_closed()`, `Sender::closed().await`, `Receiver::try_recv()` (sync) exist — a dropped
  receiver is observable by the reader before it queries. — [tokio 1.54.1 sync/oneshot.rs](https://docs.rs/crate/tokio/1.54.1/source/src/sync/oneshot.rs) [primary]
  (needs tokio's `sync` feature, not enabled today; async-channel's `Sender::is_closed()` on a `bounded(1)` gives the
  same signal with no feature change [primary, same lib.rs].)
- `async-priority-channel` 0.2.0: an async MPMC channel, bounded or unbounded, where "pending messages are delivered
  in order of priority", with `try_send`. — [docs.rs](https://docs.rs/async-priority-channel/latest/async_priority_channel/) [primary; release date and maintenance not shown]
- `generation.rs` already does tick-side priority for generation tasks: in-flight cap (`max_tasks`) and per-tick cap
  (`tasks_per_tick`), wanted chunks merged by `ClientChunks::rank` with dedup by `ChunkPos`, `cancel_unwanted` before
  starting new work. — [generation.rs](../../crates/game_server/src/world/generation.rs) [primary, repo]

### Inferences
- **Priority belongs on the tick** [inference]: the tick is the only place that knows the current player positions;
  a reader-side heap would be ordered by stale distances, would need re-keying when players move, and would put a
  lock shared with the tick on the hot path (a `std::sync::Mutex` held for a heap push is microseconds, but it is
  still a tick-side lock the `generation.rs` pattern avoids). With a window of W in-flight loads re-filled
  nearest-first every tick, a chunk that becomes the nearest waits at most for the W already queued (~ms when cached).
  `async-priority-channel` would add a dependency for a problem the window already solves.
- **Window sizing** [inference]: because the tick refills once per tick, the load rate is capped at
  `W × TICK_HZ` (W = 64 → ~1,900 chunks/s at 30 Hz) whatever the disk does; with cached point loads costing ~10–30 µs
  of worker time (throughput note §3), two readers finish a 64-chunk window in ~1 ms. So W, not the reader count,
  is the throughput knob; make it a setting (`chunk_loads_in_flight`, plus `chunk_loads_per_tick` for the per-tick
  start cap and `chunk_load_results_per_tick` for the drain cap, mirroring the generation limits) and set the load
  channel's capacity ≥ W so `Full` only happens if the database thread is stuck.
- **Dedup** [inference]: comes free from the S4b "acquiring" set (a chunk is sent at most once while acquiring); the
  database thread need not dedup. A batch must never contain the same key twice (build it from a sorted, deduped
  list), or the journal query returns duplicate rows.
- **Cancellation** [inference], from cheapest to fanciest:
  1. *Discard late*: never cancel queued loads; when a result arrives for a chunk nobody wants any more, drop it (it
     is only a read). With a small W this is enough, and it is what "a result never replaces a loaded chunk" already
     implies.
  2. *Flag*: each in-flight load carries an `Arc<AtomicBool>`; the tick's `cancel_unwanted` sets it; the reader
     checks it right before querying and replies `Cancelled` (so the tick's in-flight accounting still balances).
  3. *Per-load reply channel*: the tick keeps a receiver per in-flight load; dropping it is the cancellation
     (`Sender::is_closed()` checked by the reader). Elegant, but the tick must poll every receiver every tick
     (O(W)) and the reply path loses its single drain point.
  Recommended: (1) now, (2) if the S4b-10 bench shows wasted loads under fast flight. `CancellationToken` needs
  tokio-util, a new dependency, for no gain over a flag. Never cancel by aborting a reader task: aborting mid-`BEGIN`
  leaves a queued rollback and, for a pooled connection, a ping-and-release task.
- **Backpressure** [inference]: `try_send` → `Full` returns the request (as `SendError::Full` does today); the tick
  leaves the chunk in "wanted, not acquiring" and retries next tick; it should count and log `Full` (a metric),
  because with capacity ≥ W it means the database thread is stalled. `Closed` means the thread died: stop
  acquiring, surface the error. Loads must not share the writer's request queue, or a full writer queue (journal
  backpressure) would also stop loads and vice versa.

### Gaps
- No public design of a "nearest-first load window" for a database-backed voxel server was found beyond the
  generation analogues already cited in the S4b report (Luanti emerge order, Paper limits).

## 4. Replies: shared channel vs per-request oneshot, batching per tick, a slow tick

### Takeaway
One bounded reply channel **for loads only** (separate from the writer's replies, so a load result never waits
behind a commit confirmation and vice versa), capacity ≥ W, drained by a tick system up to a per-tick cap; each
reply carries the ticket/`ChunkPos` it answers and `Found { revision, format, codec, bytes, edits } | Absent |
Failed(DbError)`. If the tick is slow, reader tasks `send().await` and simply stop pulling new loads: natural,
bounded backpressure that never blocks the writer.

### Cited Findings
- The existing writer replies are `Reply { id, result }` on an `async_channel::bounded(capacity)` drained with
  `try_recv` once per tick; `DbClient::pending` counts unanswered requests. — [writer.rs](../../crates/game_persistence/src/writer.rs) [primary, repo]
- async-channel's `send().await` waits for room without blocking the thread; `try_recv` is sync. — [async-channel 2.5.0 lib.rs](https://docs.rs/crate/async-channel/2.5.0/source/src/lib.rs) [primary]

### Inferences
- **Why not reuse the writer's reply queue** [inference]: replies there are in request order and the writer relies on
  it (`call_blocking` matches ids sequentially); interleaving load results would break that ordering assumption and
  let a burst of loads fill the queue the writer needs for its confirmations (which, in S4b-4, gate unloading).
- **Why a shared channel rather than oneshots** [inference]: one drain loop with a cap, one `pending`-style counter,
  no per-load allocation or per-tick O(W) polling; cancellation does not need the oneshot (see §3).
- **Slow tick** [inference]: with capacity ≥ W and the tick never having more than W loads in flight, a reader's
  `send` never waits. If the cap per tick is lower than what arrives, results wait in the channel (bounded by W),
  not in SQLite: the read transaction is already closed when the reply is sent, so a slow tick cannot hold a
  snapshot or starve checkpoints. Payload memory is bounded by W × max blob size.
- **Deterministic application** [inference]: drained results should be applied in a deterministic order (e.g. sort
  the drained batch by `ChunkPos`, as `collect_generated` resumes after the last loaded chunk), not in arrival order,
  which depends on which reader finished first.
- **`DbClient` shape**: a `LoadClient` half (or methods on `DbClient`) with `try_load(keys) -> Result<LoadTicket,
  SendError>` and `try_recv_load() -> Result<Option<LoadReply>, DbError>`, both never waiting (INV-09), mirrors the
  existing API [inference].

### Gaps
- None specific; sizing to be validated in S4b-10.

## 5. Batched reads (`json_each`) vs N single lookups on N connections, for nearest-first latency

### Takeaway
Both are correct; they trade per-statement overhead against head-of-line latency. Use **small batches** (≤ 16 keys,
a setting) of the nearest chunks, sorted by key inside the batch, with at least as many batches in flight as there
are readers; one constant-text statement per table with the key list bound as a JSON array text. Single lookups
(batch size 1) are the right default if the bench shows per-round-trip cost is negligible, because they give the best
nearest-first latency and per-chunk cancellation.

### Cited Findings
- JSON functions are "built into SQLite by default, as of SQLite version 3.38.0 (2022-02-22)"; `json_each(X)` walks
  "only the immediate children of the top-level array"; its `value` column returns SQL integers for integer
  elements. — [SQLite JSON](https://sqlite.org/json1.html) [primary] (the project requires SQLite ≥ 3.51.3,
  `MIN_SQLITE_VERSION` in `database.rs` [primary, repo])
- The optimizer can use an index for "column IN (subquery)"; the plan actually chosen should be checked with
  `EXPLAIN QUERY PLAN`. — [SQLite optimizer overview](https://www.sqlite.org/optoverview.html) [primary]
- The worker streams rows one by one through the 50-slot row channel; `fetch_all` collects them on the runtime
  side. — [worker.rs](https://docs.rs/crate/sqlx-sqlite/0.9.1/source/src/connection/worker.rs) [primary]
- Project rule: SQL is `&'static str` with bound parameters, never `format!` (`AGENTS.md` of `game_persistence`)
  [primary, repo]: binding the key list as one JSON text parameter keeps the SQL text constant (and cached: it has
  an argument, §1).

### Inferences
- **Statements** [inference] (key = packed `ChunkKey` as `i64`; JSON text built from integers only, e.g.
  `"[12,13,40]"`, so no escaping issue and no `serde_json` needed):
  - `SELECT key, format, codec, raw_len, revision, data FROM chunk WHERE key IN (SELECT value FROM json_each(?1))`
  - `SELECT chunk, seq, revision, local, block FROM chunk_edits WHERE chunk IN (SELECT value FROM json_each(?1))
    ORDER BY chunk, seq` (the `WITHOUT ROWID` primary key `(chunk, seq)` already yields this order; the `ORDER BY`
    documents it and should cost nothing — check with `EXPLAIN QUERY PLAN` in a test that it reads
    `SEARCH chunk_edits USING PRIMARY KEY (chunk=?)` and `SEARCH chunk USING INTEGER PRIMARY KEY (rowid=?)`, with no
    `USE TEMP B-TREE FOR ORDER BY`).
  - Both inside one deferred `BEGIN … COMMIT` on the reader's connection (§1). Keys absent from the `chunk` result
    are `Absent` — unless journal rows exist for them, which is the S4b "edits without a blob" corruption case.
- **Latency model** [inference]: a batch of k cached keys costs ~1 round trip + k × (seek + copy) on one worker, and
  the first chunk is usable only when the whole batch returns; k single lookups spread over N connections cost k
  round trips but N run at once and the nearest returns first. On cold storage (HDD, 5–10 ms per random read per the
  throughput note), one batch serializes its reads on one connection (queue depth 1), while N singles keep N reads
  outstanding. Hence small batches, many in flight; and sorting keys inside a batch helps leaf-page locality
  (~8 chunks per leaf).
- **Fixed-arity alternative** (`key IN (?1,…,?16)` padded with an impossible key) avoids JSON parsing but binds 16
  parameters; JSON parsing of ≤ 16 integers is negligible either way. Not worth the extra code [inference].

### Gaps
- No public benchmark compares `json_each` IN-lists, fixed-arity IN and single lookups in SQLite (also noted in the
  throughput note); S4b-10 should measure p50/p99 time-to-first-chunk for batch sizes 1, 4, 16 with 2 readers, warm
  and cold cache.

## 6. Testing: "a load does not wait behind a stalled write", snapshot consistency, read-your-writes

### Takeaway
Make the writer stall on a **lock or gate the test controls**, never on a sleep: either an external connection that
holds `BEGIN IMMEDIATE` (the writer's next write then sits in SQLite's busy handler on its worker thread), or a
`#[cfg(test)]` request that opens the writer's `BEGIN IMMEDIATE` transaction, writes, and awaits a gate before
committing. While stalled, a load must answer, and the stalled write must not have answered. Both fail on today's
serial `serve()`, so they are proper "failed before" tests.

### Cited Findings
- `busy_timeout` makes a blocked statement wait inside SQLite (set at establish time on the connection);
  `BEGIN IMMEDIATE` takes the write lock at the start (see `database.rs`'s module doc). — [establish.rs](https://docs.rs/crate/sqlx-sqlite/0.9.1/source/src/connection/establish.rs), [database.rs](../../crates/game_persistence/src/database.rs) [primary]
- In WAL mode readers keep seeing their snapshot while another connection writes ("historic snapshot"). — [SQLite transactions](https://www.sqlite.org/lang_transaction.html) [primary]
- Crate test rules: real files in a per-test `TempDir`, async code with `block_on` on a current-thread runtime, never
  `#[sqlx::test]` with a `DATABASE_URL`. — `crates/game_persistence/AGENTS.md` [primary, repo] (note: the S4b plan's
  test column mentions `#[sqlx::test]` for S4b-2; that conflicts with this rule.)

### Inferences
- **Test A, external lock** (no production hook) [inference]: open the world with `busy_timeout` = 30 s in the test
  settings; in the test, connect a separate `SqliteConnection` to the same file and run `BEGIN IMMEDIATE` + one
  `INSERT` (uncommitted). `try_send(SetMeta)` (the writer blocks in its own `BEGIN IMMEDIATE`), then `try_load(k)`.
  Poll both reply queues in a loop with a generous real-time deadline (e.g. 5 s, far below the 30 s busy timeout):
  assert the load reply arrives (`Absent`, or `Found` for a pre-seeded chunk) **while** no `MetaSet` reply has
  arrived; then `COMMIT` the external transaction and assert `MetaSet` arrives. Whether the writer was already in the
  busy handler when the load was sent does not matter: the load must not wait in either case, so the test has no
  race. On today's code the load waits up to 30 s behind `SetMeta`, so the deadline fails it.
- **Test B, gate hook** (stronger, also checks snapshots) [inference]: a `#[cfg(test)]` request variant (crate-internal
  enum, not the network protocol) whose handler does `begin_with("BEGIN IMMEDIATE")`, writes a new blob for chunk C
  and deletes C's journal rows (a checkpoint), then awaits a test-owned `async_channel` gate before `commit`. While
  gated: a load of C must return the **old** blob **and** the old journal rows (same snapshot). After releasing the
  gate and receiving the confirmation: a new load returns the new blob and no rows. Never "old blob + no rows" or
  "new blob + old rows". Running the same scenario with the two selects outside a transaction is the negative control
  (it can show the torn read only if the commit lands between them, which the gate lets the test force by releasing
  it between two test-controlled steps — e.g. a second gate inside a test-only load path; optional).
- **Read-your-writes at the database layer** [inference]: the writer replies only after `commit()` returns, and a
  read transaction started afterwards on another connection sees that commit; test: send `CommitTick`, wait for its
  confirmation, then load → `Found` with the confirmed revision. The pending-save map that covers the window
  *before* confirmation is tick-side (S4b-4/S4b-5) and is tested there with a fake writer that withholds
  confirmations: a reload of a chunk with a pending save must come from the map and must not even send a load.
- **Shutdown test** [inference]: with loads queued and a write gated, `WriterThread::shutdown` must return (readers
  exit, `wal_checkpoint(TRUNCATE)` not stuck behind a reader): bound it with a deadline in the test.
- **Determinism**: assert on outcomes and ordering relations, never on timings; the only clock use is a failure
  deadline [inference].

### Gaps
- Whether the bundled SQLite build's busy handler sleeps in coarse steps (affecting how quickly Test A's write
  resumes after the external `COMMIT`) was not checked; it only affects test duration, not correctness.
