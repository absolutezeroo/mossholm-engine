//! Kill tests (step S4b-9a of `reports/Chunk persistence S4b.md`): the world database survives
//! its process being killed while it commits ticks.
//!
//! The test binary re-executes itself as a child (the ignored test [`kill_child`], which reads
//! its seed on the first line of stdin and its folder on the rest, so no environment variable
//! is involved; a run with no stdin, or a terminal, returns at once). The child opens a world
//! database and commits a seeded workload of ticks through the real writer, flat out: block
//! edits on a few chunks, now and then a burst over a whole chunk (large blobs, overflow
//! pages), checkpoints on a chunk's first edit, every few rows and at random, and a WAL
//! checkpoint every few milliseconds (so kills also land while the WAL is copied into the
//! main file). It prints `sent N` before tick `N` is handed to the writer and `acked N` once
//! its `TickCommitted` is read. The parent kills it (`Child::kill`: `TerminateProcess` on
//! Windows, `SIGKILL` on Unix) after a seeded number of acknowledged ticks, then reopens the
//! world the way a restarted server does (`WorldDb::open`: WAL recovery on the writer
//! connection, `quick_check`, migrations) and checks the oracle:
//!
//! - `PRAGMA integrity_check` is `ok` (run while the world is open, on a connection of its
//!   own);
//! - no journal row without its chunk's checkpoint, anywhere, and every chunk loads (the real
//!   loader's checks: rows in revision sequence);
//! - the database is exactly the model after `N` ticks for some `N` with
//!   `acked <= N <= sent`, every block of every chunk and its revision, and holds as many
//!   chunks as the model saved: whole ticks, in order, none lost once acknowledged (WAL makes
//!   a commit durable across a process crash whatever `synchronous` says).
//!
//! What random kills cannot do: choose their moment. The seed sets when the parent kills,
//! not where the child is then, so a failure names its seed but may not reproduce; and a kill
//! lands inside a transaction's few milliseconds only by chance. So the child can also stop
//! at an exact kill point (step S4b-9b, `game_persistence::failpoints`, enabled for this
//! crate's tests): at the k-th pass of a named point it prints `at <point>` and parks the
//! writer thread there, and the parent kills it then. The oracle is exact: killed inside tick
//! k's transaction (its journal rows written, or everything before `COMMIT`), the database
//! holds exactly k - 1 ticks; killed after its `COMMIT`, before the reply, exactly k. A moment
//! between two of SQLite's own page writes stays out of reach of any Rust-side point, which
//! is what the bursts and the frequent WAL checkpoints are for.
//!
//! `kills_at_seeded_moments_never_lose_an_acknowledged_tick` runs 20 seeds,
//! `kills_at_each_kill_point_leave_whole_ticks` 5 per kill point; the ignored
//! `kills_at_many_seeded_moments` runs 300
//! (`cargo nextest run -p game_persistence --run-ignored only kills_at_many`).

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test harness outside #[test] functions: a failure must abort the test"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use game_persistence::failpoints::{
    TICK_BEFORE_COMMIT, TICK_CHUNKS_WRITTEN, TICK_COMMITTED, TICK_EDITS_WRITTEN,
};
use game_persistence::{
    Checkpoint, ChunkBlob, ChunkKey, DbClient, DbSettings, JournalEdit, Outcome, Request,
    SendError, TickBatch, WorldDb, failpoints,
};
use game_protocol::{ChunkPayload, EncodedChunk};
use game_voxel::{BlockId, ChunkPos, ChunkRevision, ChunkStorage, LocalPos};

/// Chunks the workload edits.
const CHUNKS: i32 = 6;
/// Cells of a chunk (32³).
const CHUNK_CELLS: u64 = 32 * 32 * 32;
/// Cells ordinary edits touch (indices `0..CELLS`); bursts touch the whole chunk.
const CELLS: u64 = 64;
/// Edits of a burst, over the whole of one chunk.
const BURST: u64 = 300;
/// Journal rows after which a chunk's next edit carries a checkpoint (as
/// `chunk_checkpoint_edits` does on the server, small here).
const CHECKPOINT_ROWS: usize = 4;
/// Ticks the child commits at most before it waits to be killed.
const MAX_TICKS: u32 = 5_000;
/// What a chunk holds before its first edit (generated terrain).
const GENERATED: BlockId = BlockId(1);
/// Every wait of the parent.
const DEADLINE: Duration = Duration::from_secs(60);

fn key(x: i32) -> ChunkKey {
    ChunkKey::of(ChunkPos::new(x, 0, 0)).unwrap()
}

fn local(index: u64) -> LocalPos {
    LocalPos::from_index(u16::try_from(index).unwrap()).unwrap()
}

/// splitmix64: a seeded sequence, the same in the child and the parent.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// One chunk of the model.
#[derive(Clone)]
struct ModelChunk {
    storage: ChunkStorage,
    revision: ChunkRevision,
    /// A checkpoint of it is in the database.
    saved: bool,
    /// Journal rows since its last checkpoint.
    rows: usize,
}

/// The workload: what the database holds after each tick, and each tick's batch.
struct Workload {
    rng: Rng,
    chunks: Vec<ModelChunk>,
}

impl Workload {
    fn new(seed: u64) -> Self {
        let chunk = ModelChunk {
            storage: ChunkStorage::Uniform(GENERATED),
            revision: ChunkRevision(0),
            saved: false,
            rows: 0,
        };
        Self {
            rng: Rng(seed),
            chunks: vec![chunk; CHUNKS as usize],
        }
    }

    /// The next tick's batch, applied to the model.
    fn next_batch(&mut self) -> TickBatch {
        let mut batch = TickBatch {
            edits: Vec::new(),
            checkpoints: Vec::new(),
            ..Default::default()
        };
        let mut due = BTreeSet::new();
        // Mostly a few edits in a corner; one tick in eight, a burst over a whole chunk.
        let burst = self.rng.below(8) == 0;
        let (count, cells) = if burst {
            (BURST, CHUNK_CELLS)
        } else {
            (1 + self.rng.below(3), CELLS)
        };
        let burst_chunk = self.rng.below(CHUNKS as u64) as usize;
        for _ in 0..count {
            let x = if burst {
                burst_chunk
            } else {
                self.rng.below(CHUNKS as u64) as usize
            };
            let local = local(self.rng.below(cells));
            let block = BlockId(2 + self.rng.below(5) as u16);
            let chunk = &mut self.chunks[x];
            chunk.storage.set(local, block);
            chunk.revision = ChunkRevision(chunk.revision.0.wrapping_add(1));
            chunk.rows += 1;
            batch.edits.push(JournalEdit {
                chunk: key(x as i32),
                revision: chunk.revision,
                local,
                block,
            });
            // As the server: the first edit of a chunk never saved, or the edit that brings
            // its journal to the threshold, carries a checkpoint.
            if !chunk.saved || chunk.rows >= CHECKPOINT_ROWS {
                due.insert(x);
            }
        }
        // And sometimes one more (the server's checkpoint scheduler), of a saved chunk.
        if self.rng.below(4) == 0 {
            let x = self.rng.below(CHUNKS as u64) as usize;
            if self.chunks[x].saved {
                due.insert(x);
            }
        }
        for x in due {
            let chunk = &mut self.chunks[x];
            batch
                .checkpoints
                .push(checkpoint(key(x as i32), chunk.revision, &chunk.storage));
            chunk.saved = true;
            chunk.rows = 0;
        }
        batch
    }
}

fn checkpoint(chunk: ChunkKey, revision: ChunkRevision, storage: &ChunkStorage) -> Checkpoint {
    let payload = match storage {
        ChunkStorage::Uniform(block) => ChunkPayload::Uniform(*block),
        _ => ChunkPayload::Encoded(
            EncodedChunk::try_from(storage.encode_compressed().unwrap()).unwrap(),
        ),
    };
    Checkpoint {
        chunk,
        revision,
        blob: ChunkBlob::from_payload(&payload).unwrap(),
    }
}

/// The child: commits the workload of its seed in the database of its folder, printing
/// `sent N` and `acked N`, until killed. Run by the parent only: stdin's first line is the
/// seed, optionally followed by a kill point and the pass to stop at (`7 tick.committed 23`),
/// the rest is the folder; with no stdin, or a terminal, it returns at once.
#[test]
#[ignore = "the child process of the kill tests, started by them"]
fn kill_child() {
    if std::io::stdin().is_terminal() {
        return;
    }
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input).unwrap();
    let Some((first, dir)) = input.split_once('\n') else {
        return;
    };
    let mut words = first.split_whitespace();
    let seed: u64 = words.next().unwrap().parse().unwrap();
    if let (Some(point), Some(pass)) = (words.next(), words.next()) {
        stop_at(point.to_owned(), pass.parse().unwrap());
    }
    // libtest wrote `test kill_child ... ` without a newline: end that line first.
    println!();
    let settings = DbSettings {
        // Kills also land while the WAL is copied into the main file.
        checkpoint_interval: Duration::from_millis(1 + seed % 20),
        ..DbSettings::default()
    };
    let WorldDb {
        mut client,
        writer: _writer,
        ..
    } = WorldDb::open(&Path::new(dir).join("world.sqlite"), settings).unwrap();
    let mut workload = Workload::new(seed);
    let mut ticks = BTreeMap::new();
    let drain = |client: &mut DbClient, ticks: &mut BTreeMap<_, u32>| {
        while let Some(reply) = client.try_recv().unwrap() {
            let tick = ticks.remove(&reply.id).unwrap();
            assert!(
                matches!(reply.result, Ok(Outcome::TickCommitted(_))),
                "tick {tick}: {:?}",
                reply.result
            );
            println!("acked {tick}");
        }
    };
    for tick in 1..=MAX_TICKS {
        let mut request = Request::CommitTick(workload.next_batch());
        // Before the writer can see it: `sent` bounds what the database may hold.
        println!("sent {tick}");
        loop {
            match client.try_send(request) {
                Ok(id) => {
                    ticks.insert(id, tick);
                    break;
                }
                Err(SendError::Full(back)) => {
                    request = back;
                    drain(&mut client, &mut ticks);
                    std::thread::sleep(Duration::from_millis(1));
                }
                Err(SendError::Closed(_)) => panic!("the writer stopped"),
            }
        }
        drain(&mut client, &mut ticks);
    }
    loop {
        drain(&mut client, &mut ticks);
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Installs the kill point hook: at the `pass`-th pass of `point`, prints `at <point>` and
/// parks the thread for good (the writer, inside or after a commit), for the parent to kill.
#[expect(
    clippy::print_stdout,
    reason = "the child tells its parent where it stopped, on stdout"
)]
fn stop_at(point: String, pass: u32) {
    use std::sync::atomic::{AtomicU32, Ordering};
    let passes = AtomicU32::new(0);
    let installed = failpoints::set_hook(move |name| {
        if name == point && passes.fetch_add(1, Ordering::SeqCst) + 1 == pass {
            println!("at {name}");
            loop {
                std::thread::park();
            }
        }
    });
    assert!(installed);
}

/// A folder of its own, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(seed: u64) -> Self {
        let dir = std::env::temp_dir().join(format!("voxel-kill-{}-{seed}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The child process, killed when dropped (a failing parent never leaves it running with the
/// database open).
struct KillOnDrop(Child);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// When the parent kills the child.
#[derive(Clone, Copy, Debug)]
enum Moment {
    /// Once it reported this many acknowledged ticks.
    Acked(u32),
    /// Once it stopped at this pass of this kill point.
    Point(&'static str, u32),
}

/// Runs the child on `seed`, kills it at a seeded number of acknowledged ticks (1 to 200), and
/// checks the database it leaves.
fn kill_and_check(seed: u64) {
    let kill_after = 1 + Rng(seed ^ 0xD1CE).below(200) as u32;
    let (temp, acked, sent) = run(seed, Moment::Acked(kill_after));
    check(seed, &temp.0, acked, sent);
}

/// Runs the child on `seed` until `moment`, kills it, and returns its folder and the highest
/// `acked` and `sent` it printed.
fn run(seed: u64, moment: Moment) -> (TempDir, u32, u32) {
    let temp = TempDir::new(seed);
    let first = match moment {
        Moment::Acked(_) => format!("{seed}"),
        Moment::Point(point, pass) => format!("{seed} {point} {pass}"),
    };
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["kill_child", "--exact", "--ignored", "--nocapture", "--test-threads=1"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        // Its panics show in the test's output (nextest prints it on failure).
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut child = KillOnDrop(child);
    stdin
        .write_all(format!("{first}\n{}", temp.0.to_str().unwrap()).as_bytes())
        .unwrap();
    drop(stdin);
    // Lines read on a thread, so that every wait has a deadline.
    let (lines, received) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if lines.send(line).is_err() {
                break;
            }
        }
    });
    let (mut sent, mut acked) = (0_u32, 0_u32);
    let note = |line: &str, sent: &mut u32, acked: &mut u32| {
        if let Some(n) = line.strip_prefix("sent ") {
            *sent = (*sent).max(n.parse().unwrap());
        } else if let Some(n) = line.strip_prefix("acked ") {
            *acked = (*acked).max(n.parse().unwrap());
        }
    };
    let deadline = Instant::now() + DEADLINE;
    let mut stopped = false;
    while !match moment {
        Moment::Acked(kill_after) => acked >= kill_after,
        Moment::Point(..) => stopped,
    } {
        let left = deadline.saturating_duration_since(Instant::now());
        match received.recv_timeout(left) {
            Ok(line) => {
                stopped |= line.starts_with("at ");
                note(&line, &mut sent, &mut acked);
            }
            Err(RecvTimeoutError::Timeout) => {
                panic!("seed {seed}: the child reported {acked} acks in {DEADLINE:?}")
            }
            Err(RecvTimeoutError::Disconnected) => panic!(
                "seed {seed}: the child died after {acked} acks: {:?}",
                child.0.wait()
            ),
        }
    }
    child.0.kill().unwrap();
    child.0.wait().unwrap();
    // What the child printed before it died.
    reader.join().unwrap();
    for line in received.try_iter() {
        note(&line, &mut sent, &mut acked);
    }
    (temp, acked, sent)
}

/// Kills the child at the `pass`-th pass of `point` and checks that the database holds exactly
/// `ticks` ticks (the caller's expectation for that point and pass).
fn kill_at_point(seed: u64, point: &'static str, pass: u32, ticks: u32) {
    let (temp, acked, sent) = run(seed, Moment::Point(point, pass));
    assert!(
        acked <= ticks && ticks <= sent,
        "seed {seed}, {point} #{pass}: {ticks} ticks expected, acked {acked}, sent {sent}"
    );
    check(seed, &temp.0, ticks, ticks);
}

/// What a check reads of a killed child's database.
struct Found {
    /// Each chunk: its blocks and revision (`None`: never saved).
    chunks: Vec<Option<(ChunkStorage, ChunkRevision)>>,
    /// Rows of the `chunk` table.
    saved: i64,
}

/// The oracle (module documentation).
fn check(seed: u64, dir: &Path, acked: u32, sent: u32) {
    let found = read(seed, &dir.join("world.sqlite"));
    let mut workload = Workload::new(seed);
    for _ in 0..acked {
        workload.next_batch();
    }
    for ticks in acked..=sent {
        // The revisions name the tick count (every tick edits): the blocks are compared once.
        if same_revisions(&workload.chunks, &found.chunks) {
            assert!(
                same_blocks(&workload.chunks, &found.chunks),
                "seed {seed}: after {ticks} ticks, the revisions are right and the blocks wrong"
            );
            let saved = workload.chunks.iter().filter(|chunk| chunk.saved).count();
            assert_eq!(
                found.saved, saved as i64,
                "seed {seed}: chunks in the database"
            );
            return;
        }
        if ticks < sent {
            workload.next_batch();
        }
    }
    panic!("seed {seed}: the database is the model after no tick count in {acked}..={sent}");
}

/// Reopens the world as a restarted server does, then reads it: integrity, orphan rows and
/// the chunk count on a connection of its own while the world is open (so the writer
/// connection did the WAL recovery and that connection is not the last to close), then every
/// chunk through the real loader.
fn read(seed: u64, path: &Path) -> Found {
    let WorldDb { loads, writer, .. } = WorldDb::open(path, DbSettings::default())
        .unwrap_or_else(|e| panic!("seed {seed}: the world does not open: {e}"));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let (integrity, orphans, saved): (String, i64, i64) = runtime.block_on(async {
        use sqlx::{ConnectOptions, Connection};
        let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(path)
            .connect()
            .await
            .unwrap();
        let integrity = sqlx::query_scalar("PRAGMA integrity_check")
            .fetch_one(&mut connection)
            .await
            .unwrap();
        let orphans = sqlx::query_scalar(
            "SELECT count(*) FROM chunk_edits WHERE chunk NOT IN (SELECT key FROM chunk)",
        )
        .fetch_one(&mut connection)
        .await
        .unwrap();
        let saved = sqlx::query_scalar("SELECT count(*) FROM chunk")
            .fetch_one(&mut connection)
            .await
            .unwrap();
        connection.close().await.unwrap();
        (integrity, orphans, saved)
    });
    assert_eq!(integrity, "ok", "seed {seed}");
    assert_eq!(orphans, 0, "seed {seed}: journal rows without a checkpoint");
    let mut chunks = Vec::new();
    for x in 0..CHUNKS {
        let chunk = loads
            .load_blocking(key(x))
            .unwrap_or_else(|e| panic!("seed {seed}: chunk {x} does not load: {e}"));
        chunks.push(chunk.map(|chunk| {
            let mut storage = chunk.blob.decode().unwrap();
            let mut revision = chunk.revision;
            for edit in &chunk.edits {
                storage.set(edit.local, edit.block);
                revision = edit.revision;
            }
            (storage, revision)
        }));
    }
    drop(loads);
    writer.shutdown().unwrap();
    Found { chunks, saved }
}

/// Whether every chunk is saved as in the model and at its revision.
fn same_revisions(model: &[ModelChunk], found: &[Option<(ChunkStorage, ChunkRevision)>]) -> bool {
    model.iter().zip(found).all(|(chunk, found)| match found {
        None => !chunk.saved,
        Some((_, revision)) => chunk.saved && *revision == chunk.revision,
    })
}

/// Whether every block of every saved chunk is the model's.
fn same_blocks(model: &[ModelChunk], found: &[Option<(ChunkStorage, ChunkRevision)>]) -> bool {
    model.iter().zip(found).all(|(chunk, found)| match found {
        None => true,
        Some((storage, _)) => (0..CHUNK_CELLS)
            .map(local)
            .all(|cell| storage.get(cell) == chunk.storage.get(cell)),
    })
}

/// 20 seeded kills, each at a seeded number of acknowledged ticks (1 to 200).
#[test]
fn kills_at_seeded_moments_never_lose_an_acknowledged_tick() {
    for seed in 0..20 {
        kill_and_check(seed);
    }
}

/// Each kill point, 5 seeded passes (ticks 1 to 150): killed inside tick k's transaction the
/// database holds exactly k - 1 ticks, killed after its `COMMIT` exactly k.
#[test]
fn kills_at_each_kill_point_leave_whole_ticks() {
    for (index, (point, committed)) in [
        (TICK_EDITS_WRITTEN, false),
        (TICK_CHUNKS_WRITTEN, false),
        (TICK_BEFORE_COMMIT, false),
        (TICK_COMMITTED, true),
    ]
    .into_iter()
    .enumerate()
    {
        for n in 0..5 {
            let seed = 500 + 10 * index as u64 + n;
            let pass = 1 + Rng(seed ^ 0xD1CE).below(150) as u32;
            let ticks = if committed { pass } else { pass - 1 };
            kill_at_point(seed, point, pass, ticks);
        }
    }
}

/// 300 more (`cargo nextest run -p game_persistence --run-ignored only kills_at_many`).
#[test]
#[ignore = "long: 300 kills"]
fn kills_at_many_seeded_moments() {
    for seed in 1_000..1_300 {
        kill_and_check(seed);
    }
}
