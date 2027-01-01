//! Kill tests of rewrites (ADR 0037's content removal): the world database survives its
//! process being killed at each kill point of a [`Rewrite`], holding exactly the rewrites
//! committed before it, whole.
//!
//! As in `kill.rs`, the test binary re-executes itself as a child (the ignored test
//! [`rewrite_child`], its kill point, pass and folder on stdin; no stdin or a terminal: it
//! returns at once). The child saves four chunks (a checkpoint each, then two journal rows
//! each), then commits [`REWRITES`] rewrites through the real writer: rewrite `r` replaces
//! chunk `r % 4` with a uniform chunk of block `r + 1` at revision `10 + r` and sets
//! `content_removal` to `r`; the last one deletes `content_removal` and sets `removed_blocks`,
//! as a removal's last batch does. At the `pass`-th pass of the kill point the writer parks and
//! the parent kills the process, reopens the world as a restarted server does
//! (`WorldDb::open`: WAL recovery, `quick_check`, migrations) and checks it is exactly the
//! model after `pass - 1` rewrites (killed inside rewrite `pass`'s transaction) or `pass`
//! (after its `COMMIT`): every chunk (blob, revision, journal rows) through the real loader,
//! both `world_meta` keys, `integrity_check` ok.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test harness outside #[test] functions: a failure must abort the test"
)]

use std::io::{BufRead, BufReader, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use game_persistence::failpoints::{
    REWRITE_BEFORE_COMMIT, REWRITE_CHUNKS_WRITTEN, REWRITE_COMMITTED,
};
use game_persistence::{
    Checkpoint, ChunkBlob, ChunkKey, DbSettings, JournalEdit, MetaChange, MetaKey, Outcome,
    Request, Rewrite, TickBatch, WorldDb, failpoints,
};
use game_protocol::ChunkPayload;
use game_voxel::{BlockId, ChunkPos, ChunkRevision, LocalPos};

/// Chunks the child saves.
const CHUNKS: i32 = 4;
/// Rewrites the child commits.
const REWRITES: u32 = 8;
/// The longest a child may take to reach its kill point.
const DEADLINE: Duration = Duration::from_secs(60);

fn key(x: i32) -> ChunkKey {
    ChunkKey::main(ChunkPos::new(x, 1, -x)).unwrap()
}

fn uniform(chunk: ChunkKey, revision: u32, block: u16) -> Checkpoint {
    Checkpoint {
        chunk,
        revision: ChunkRevision(revision),
        blob: ChunkBlob::from_payload(&ChunkPayload::Uniform(BlockId(block))).unwrap(),
        parts: None,
        fluids: None,
    }
}

fn edit(chunk: ChunkKey, revision: u32, index: u16) -> JournalEdit {
    JournalEdit {
        chunk,
        revision: ChunkRevision(revision),
        local: LocalPos::from_index(index).unwrap(),
        block: BlockId(2),
        second: BlockId::AIR,
        fluid: BlockId::AIR,
    }
}

/// Rewrite `r` (1 to [`REWRITES`]).
fn rewrite(r: u32) -> Rewrite {
    let chunk = key(i32::try_from(r).unwrap() % CHUNKS);
    let block = u16::try_from(r).unwrap() + 1;
    let meta = if r == REWRITES {
        vec![
            MetaChange {
                key: MetaKey::ContentRemoval,
                value: None,
            },
            MetaChange {
                key: MetaKey::RemovedBlocks,
                value: Some("done".to_owned()),
            },
        ]
    } else {
        vec![MetaChange {
            key: MetaKey::ContentRemoval,
            value: Some(r.to_string()),
        }]
    };
    Rewrite {
        checkpoints: vec![uniform(chunk, 10 + r, block)],
        forgotten: Vec::new(),
        sky: Vec::new(),
        meta,
    }
}

/// What the database must hold after `done` rewrites.
struct Expected {
    /// Each chunk: its checkpoint's revision, its blob's block, its journal rows.
    chunks: Vec<(u32, u16, usize)>,
    removal: Option<String>,
    removed: Option<String>,
}

fn expected(done: u32) -> Expected {
    let chunks = (0..CHUNKS)
        .map(|x| {
            let last = (1..=done).rfind(|&r| i32::try_from(r).unwrap() % CHUNKS == x);
            match last {
                Some(r) => (10 + r, u16::try_from(r).unwrap() + 1, 0),
                // The checkpoint at 1 and the two journal rows after it.
                None => (1, 1, 2),
            }
        })
        .collect();
    Expected {
        chunks,
        removal: (1..REWRITES).contains(&done).then(|| done.to_string()),
        removed: (done == REWRITES).then(|| "done".to_owned()),
    }
}

/// The child: saves the chunks, then commits the rewrites, printing `acked r` after each,
/// parked at the kill point's pass for its parent to kill.
#[test]
#[ignore = "the child process of the rewrite kill tests, started by them"]
fn rewrite_child() {
    if std::io::stdin().is_terminal() {
        return;
    }
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input).unwrap();
    let Some((first, dir)) = input.split_once('\n') else {
        return;
    };
    let mut words = first.split_whitespace();
    let (Some(point), Some(pass)) = (words.next(), words.next()) else {
        return;
    };
    stop_at(point.to_owned(), pass.parse().unwrap());
    println!();
    let WorldDb {
        mut client,
        writer: _writer,
        ..
    } = WorldDb::open(&Path::new(dir).join("world.sqlite"), DbSettings::default()).unwrap();
    let saved = TickBatch {
        checkpoints: (0..CHUNKS).map(|x| uniform(key(x), 1, 1)).collect(),
        ..TickBatch::default()
    };
    let edits = TickBatch {
        edits: (0..CHUNKS)
            .flat_map(|x| [edit(key(x), 2, 5), edit(key(x), 3, 6)])
            .collect(),
        ..TickBatch::default()
    };
    for batch in [saved, edits] {
        assert!(matches!(
            client.call_blocking(Request::CommitTick(batch)),
            Ok(Outcome::TickCommitted(_))
        ));
    }
    for r in 1..=REWRITES {
        assert!(matches!(
            client.call_blocking(Request::Rewrite(rewrite(r))),
            Ok(Outcome::Rewritten(_))
        ));
        println!("acked {r}");
    }
    // Every pass the parent asks for is reached above: wait to be killed.
    loop {
        std::thread::park();
    }
}

/// At the `pass`-th pass of `point`, prints `at <point>` and parks the writer for good.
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

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("voxel-kill-rewrite-{}-{name}", std::process::id()));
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

struct KillOnDrop(Child);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Runs the child until it parks at `point`'s `pass`, kills it, and gives its folder and the
/// highest rewrite it acknowledged.
fn run(point: &'static str, pass: u32) -> (TempDir, u32) {
    let temp = TempDir::new(&format!("{}-{pass}", point.replace('.', "_")));
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "rewrite_child",
            "--exact",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut child = KillOnDrop(child);
    stdin
        .write_all(format!("{point} {pass}\n{}", temp.0.to_str().unwrap()).as_bytes())
        .unwrap();
    drop(stdin);
    let (lines, received) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if lines.send(line).is_err() {
                break;
            }
        }
    });
    let mut acked = 0;
    let note = |line: &str, acked: &mut u32| {
        if let Some(n) = line.strip_prefix("acked ") {
            *acked = (*acked).max(n.parse().unwrap());
        }
    };
    let deadline = Instant::now() + DEADLINE;
    loop {
        match received.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(line) if line.starts_with("at ") => break,
            Ok(line) => note(&line, &mut acked),
            Err(RecvTimeoutError::Timeout) => panic!("{point} #{pass}: never reached"),
            Err(RecvTimeoutError::Disconnected) => {
                panic!("{point} #{pass}: the child died: {:?}", child.0.wait())
            }
        }
    }
    child.0.kill().unwrap();
    child.0.wait().unwrap();
    reader.join().unwrap();
    for line in received.try_iter() {
        note(&line, &mut acked);
    }
    (temp, acked)
}

/// Reopens the world and checks it holds exactly `done` rewrites.
fn check(dir: &Path, done: u32, what: &str) {
    let path = dir.join("world.sqlite");
    let WorldDb {
        mut client,
        loads,
        writer,
        ..
    } = WorldDb::open(&path, DbSettings::default()).unwrap();
    let integrity = {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(async {
            use sqlx::Connection as _;
            let mut connection = sqlx::sqlite::SqliteConnection::connect_with(
                &sqlx::sqlite::SqliteConnectOptions::new().filename(&path),
            )
            .await
            .unwrap();
            let check: Vec<String> = sqlx::query_scalar("PRAGMA integrity_check")
                .fetch_all(&mut connection)
                .await
                .unwrap();
            connection.close().await.unwrap();
            check
        })
    };
    assert_eq!(integrity, ["ok"], "{what}");
    let want = expected(done);
    for (x, &(revision, block, rows)) in (0..CHUNKS).zip(&want.chunks) {
        let stored = loads.load_blocking(key(x)).unwrap().unwrap();
        let found = (
            stored.revision.0,
            stored
                .blob
                .decode()
                .unwrap()
                .palette()
                .map(<[BlockId]>::to_vec),
            stored.edits.len(),
        );
        assert_eq!(
            found,
            (revision, Some(vec![BlockId(block)]), rows),
            "{what}: chunk {x} after {done} rewrites"
        );
    }
    assert_eq!(
        client.meta_blocking(MetaKey::ContentRemoval).unwrap(),
        want.removal,
        "{what}"
    );
    assert_eq!(
        client.meta_blocking(MetaKey::RemovedBlocks).unwrap(),
        want.removed,
        "{what}"
    );
    drop(loads);
    writer.shutdown().unwrap();
}

#[test]
fn kills_at_each_rewrite_point_leave_whole_rewrites() {
    let points = [
        (REWRITE_CHUNKS_WRITTEN, false),
        (REWRITE_BEFORE_COMMIT, false),
        (REWRITE_COMMITTED, true),
    ];
    for (point, committed) in points {
        for pass in [1, 3, REWRITES] {
            let (temp, acked) = run(point, pass);
            let done = if committed { pass } else { pass - 1 };
            assert_eq!(
                acked,
                pass - 1,
                "{point} #{pass}: acknowledged before the point"
            );
            check(&temp.0, done, &format!("{point} #{pass}"));
        }
    }
}
