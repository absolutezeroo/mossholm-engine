//! Kill tests (step S4b-9a of `reports/Chunk persistence S4b.md`, players since step S4c-9 of
//! `reports/Player persistence S4c.md`): the world database survives its process being killed
//! while it commits ticks.
//!
//! The test binary re-executes itself as a child (the ignored test [`kill_child`], which reads
//! its seed on the first line of stdin and its folder on the rest, so no environment variable
//! is involved; a run with no stdin, or a terminal, returns at once). The child opens a world
//! database and commits a seeded workload of ticks through the real writer, flat out: block
//! edits on a few chunks, now and then a burst over a whole chunk (large blobs, overflow
//! pages), checkpoints on a chunk's first edit, every few rows and at random, and a WAL
//! checkpoint every few milliseconds (so kills also land while the WAL is copied into the
//! main file). The same ticks carry two to four players (their own seeded sequence, so the
//! chunk part is the same as before them): created now and then (a `dev_client` identity, ids
//! from `OpenInfo::next_player` up), joined again (session + 1), saved with a new snapshot
//! (any `i32` position, any yaw, flying or not), every batch valid (one creation or join and
//! one save per player a tick, a save at the session the player ends the tick in); most ticks
//! carry players and blocks, some blocks only, a few players only. One tick in three with
//! players also carries a permission change (a sequence of its own): a role set,
//! replaced or cleared, a grant given, renewed or revoked, by the console or a player,
//! always valid. A tick with edits also sets or deletes a stored sky row (ADR 0042, a
//! sequence of its own) of a chunk it edits, compared through the real sky load, and sets or
//! deletes the stored surface (ADR 0046, a sequence of its own) of that chunk's
//! column, compared through the real surface load and the table's row count; and it sets or deletes
//! the records (ADR 0053, a sequence of its own) of a few cells of a chunk it edits, and says when
//! that chunk left the loaded world or that it is back, compared through the real chunk load; and creatures
//! (ADR 0096, a sequence of its own) come with land, go from one chunk into another or are no more, compared
//! through the real loads of each chunk: one that crossed is in one chunk alone. Every
//! tick carries
//! the world's clock (ADR 0052, a sequence of its own: a few game ticks later than the tick
//! before, or none), compared as a restarted server reads it.
//! It prints `sent N` before
//! tick `N` is handed to the writer and `acked N` once its `TickCommitted` is read. The parent
//! kills it (`Child::kill`: `TerminateProcess` on Windows, `SIGKILL` on Unix) after a seeded
//! number of acknowledged ticks, then reopens the world the way a restarted server does
//! (`WorldDb::open`: WAL recovery on the writer connection, `quick_check`, migrations) and
//! checks the oracle:
//!
//! - `PRAGMA integrity_check` is `ok` (run while the world is open, on a connection of its
//!   own);
//! - no journal row without its chunk's checkpoint, anywhere, and every chunk loads (the real
//!   loader's checks: rows in revision sequence);
//! - `PRAGMA foreign_key_check` is empty, and no `player_state` without its `player`, no
//!   `player` without its state, no identity without its state;
//! - every item stack's ledger adds up to what it holds, and the stacks of each player (made,
//!   split, merged, moved, swapped and destroyed by the ticks) and their count are the
//!   model's at that same `N`;
//! - every player of the model after `acked` ticks is there, its session never behind;
//! - the database is exactly the model after `N` ticks for some `N` with
//!   `acked <= N <= sent`, chunks, players and clock at the **same** `N`: every block of every chunk
//!   and its revision, as many chunks as the model saved, and every player (its id, identity,
//!   session and snapshot, read through `PlayerLoads` as the server does) and no other
//!   (`player` and `player_identity` rows counted), and its roles, grants and audit rows at
//!   that same `N`: whole ticks, in order, none lost once
//!   acknowledged (WAL makes a commit durable across a process crash whatever `synchronous`
//!   says).
//!
//! What random kills cannot do: choose their moment. The seed sets when the parent kills,
//! not where the child is then, so a failure names its seed but may not reproduce; and a kill
//! lands inside a transaction's few milliseconds only by chance. So the child can also stop
//! at an exact kill point (`game_persistence::failpoints`, enabled for this
//! crate's tests): at the k-th pass of a named point it prints `at <point>` and parks the
//! writer thread there, and the parent kills it then. The oracle is exact: killed inside tick
//! k's transaction (its new players, joins and journal rows written, then its checkpoints,
//! then everything before `COMMIT`), the database holds exactly k - 1 ticks, neither its
//! chunk rows nor its player rows; killed after its `COMMIT`, before the reply, exactly k,
//! both. Besides the seeded passes, each point is also hit inside a tick that creates a
//! player, joins another, saves one and writes journal rows and checkpoints (the first such
//! tick of a seed, found by the parent). A moment between two of SQLite's own page writes
//! stays out of reach of any Rust-side point, which is what the bursts and the frequent WAL
//! checkpoints are for.
//!
//! `kills_at_seeded_moments_never_lose_an_acknowledged_tick` runs 20 seeds,
//! `kills_at_each_kill_point_leave_whole_ticks` 6 per kill point; the ignored
//! `kills_at_many_seeded_moments` runs 300
//! (`cargo nextest run -p game_persistence --run-ignored only kills_at_many`).

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test harness outside #[test] functions: a failure must abort the test"
)]

#[path = "kill/found.rs"]
mod found;
#[path = "kill/workload.rs"]
mod workload;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, IsTerminal, Read, Write};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use game_persistence::failpoints::{
    TICK_BEFORE_COMMIT, TICK_CHUNKS_WRITTEN, TICK_COMMITTED, TICK_EDITS_WRITTEN, TICK_ITEMS_WRITTEN,
};
use game_persistence::{
    CreatureWrite, DbClient, DbSettings, OpenInfo, Outcome, Request, SendError, WorldDb, failpoints,
};
use game_protocol::PlayerId;
use game_voxel::BlockId;

use found::{read, same_blocks, same_permissions, same_players, same_revisions};
use workload::{Rng, Workload};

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
/// Players the workload creates: between these two, seeded.
const MIN_PLAYERS: u64 = 2;
const MAX_PLAYERS: u64 = 4;
/// The kill points, and whether a kill there comes after the tick's `COMMIT`.
const POINTS: [(&str, bool); 5] = [
    (TICK_EDITS_WRITTEN, false),
    (TICK_CHUNKS_WRITTEN, false),
    (TICK_ITEMS_WRITTEN, false),
    (TICK_BEFORE_COMMIT, false),
    (TICK_COMMITTED, true),
];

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
        info: OpenInfo { next_player, .. },
        ..
    } = WorldDb::open(&Path::new(dir).join("world.sqlite"), settings).unwrap();
    // The workload gives ids from a new world's floor up.
    assert_eq!(next_player, Some(PlayerId::FIRST));
    // Its item ids come from one block, far more than its ticks can use.
    let block = NonZeroU32::new(1_000_000).unwrap();
    assert_eq!(client.reserve_item_ids_blocking(block).unwrap().get(), 1);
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
                    request = *back;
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

/// The oracle (module documentation).
fn check(seed: u64, dir: &Path, acked: u32, sent: u32) {
    let found = read(seed, &dir.join("world.sqlite"));
    let mut workload = Workload::new(seed);
    for _ in 0..acked {
        workload.next_batch();
    }
    // No acknowledged creation lost, no session behind an acknowledged join.
    for model in &workload.players {
        let stored = found
            .players
            .iter()
            .find(|(_, stored)| stored.player == model.stored.player);
        assert!(
            stored.is_some_and(|(_, stored)| stored.session >= model.stored.session),
            "seed {seed}: player {} lost or behind an acknowledged tick: {stored:?}",
            model.stored.player.get()
        );
    }
    for ticks in acked..=sent {
        // The revisions name the tick count (every tick edits a chunk or changes players, and
        // a tick without edits is told apart by its players): the blocks are compared once.
        if same_revisions(&workload.chunks, &found.chunks)
            && same_players(&workload.players, &found)
        {
            // The same tick count, whole: its sky rows rode its transaction.
            assert_eq!(
                workload.sky, found.sky,
                "seed {seed}: after {ticks} ticks, the chunks and players are right and the \
                 sky rows wrong"
            );
            // And its surface rows, no other.
            assert_eq!(
                workload.surface, found.surface,
                "seed {seed}: after {ticks} ticks, the chunks and players are right and the \
                 surface rows wrong"
            );
            let surfaces = workload.surface.iter().flatten().count();
            assert_eq!(
                found.surface_rows, surfaces as i64,
                "seed {seed}: surface rows in the database"
            );
            // And its records. A chunk never saved has none: its first edit saves it.
            for (x, (model, stored)) in workload.timed.iter().zip(&found.timed).enumerate() {
                assert_eq!(
                    model.stored(),
                    stored.clone().unwrap_or_default(),
                    "seed {seed}: after {ticks} ticks, the chunks and players are right and the \
                     records of chunk {x} wrong"
                );
            }
            // The clock of that tick, neither of an earlier one nor ahead.
            assert_eq!(
                workload.clock, found.clock,
                "seed {seed}: after {ticks} ticks, the chunks and players are right and the \
                 clock wrong"
            );
            // Its stacks, no other (the players' loads compared what each holds).
            assert_eq!(
                found.stacks,
                workload.stacks() as i64,
                "seed {seed}: stacks in the database"
            );
            // What the mods noted in it, and nothing else.
            assert_eq!(
                workload.mod_data(),
                found.mod_data,
                "seed {seed}: after {ticks} ticks, the chunks and players are right and what \
                 the mods keep wrong"
            );
            // Its creatures: each once, in the one chunk it was last in, and the land given.
            let creatures: Vec<_> = (0..CHUNKS).map(|x| workload.creatures_in(x)).collect();
            assert_eq!(
                creatures, found.creatures,
                "seed {seed}: after {ticks} ticks, the chunks and players are right and the \
                 creatures wrong"
            );
            assert_eq!(
                found.creature_rows,
                workload.creatures.len() as i64,
                "seed {seed}: creatures in the database"
            );
            let index = &found.creature_index;
            let given: Vec<_> = workload.land.iter().cloned().collect();
            assert_eq!(
                (index.last, &index.given),
                (workload.last_creature, &given),
                "seed {seed}: the last number given to a creature, and the land"
            );
            // Its permission changes too.
            assert!(
                same_permissions(&workload, &found),
                "seed {seed}: after {ticks} ticks, the chunks and players are right and the \
                 permissions wrong: roles {:?}, grants {:?}, {} audit rows",
                found.roles,
                found.grants,
                found.audit_rows
            );
            assert!(
                same_blocks(&workload.chunks, &found.chunks),
                "seed {seed}: after {ticks} ticks, the revisions and the players are right and \
                 the blocks wrong"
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

/// 20 seeded kills, each at a seeded number of acknowledged ticks (1 to 200).
#[test]
fn kills_at_seeded_moments_never_lose_an_acknowledged_tick() {
    for seed in 0..20 {
        kill_and_check(seed);
    }
}

/// Each kill point, 5 seeded passes (ticks 1 to 150), then the first tick of a seed that
/// writes every kind of row: killed inside tick k's transaction the database holds exactly
/// k - 1 ticks (none of tick k's chunk or player rows), killed after its `COMMIT` exactly k.
#[test]
fn kills_at_each_kill_point_leave_whole_ticks() {
    for (index, (point, committed)) in POINTS.into_iter().enumerate() {
        for n in 0..5 {
            let seed = 500 + 10 * index as u64 + n;
            let pass = 1 + Rng(seed ^ 0xD1CE).below(150) as u32;
            let ticks = if committed { pass } else { pass - 1 };
            kill_at_point(seed, point, pass, ticks);
        }
        let (seed, pass) = tick_with_every_row(600 + 100 * index as u64);
        let ticks = if committed { pass } else { pass - 1 };
        kill_at_point(seed, point, pass, ticks);
    }
}

/// Seeds tried for a tick with every kind of row: ten of them in one tick is rare, and the
/// search writes nothing.
const SEEDS_SEARCHED: u64 = 2_000;

/// The first seed from `from` (and its first tick within 150) whose tick creates a player,
/// joins another, saves one, writes journal rows and checkpoints, and changes a player's
/// permissions (written last, in the same transaction), sky rows (ADR 0042), a surface row (ADR
/// 0046), item operations and a creature that goes from one chunk into another (ADR 0096): a kill inside it must
/// show none of them, a kill after its `COMMIT` all of them. Every tick passes every kill
/// point once (no batch is empty), so the tick is the pass.
fn tick_with_every_row(from: u64) -> (u64, u32) {
    for seed in from..from + SEEDS_SEARCHED {
        let mut workload = Workload::new(seed);
        for tick in 1..=150 {
            let batch = workload.next_batch();
            if !batch.new_players.is_empty()
                && !batch.joins.is_empty()
                && !batch.player_saves.is_empty()
                && !batch.edits.is_empty()
                && !batch.checkpoints.is_empty()
                && !batch.permissions.is_empty()
                && !batch.sky.is_empty()
                && !batch.surface.is_empty()
                && !batch.items.is_empty()
                && !batch.mod_data.is_empty()
                && batch.creatures.iter().any(goes_over)
            {
                return (seed, tick);
            }
        }
    }
    panic!(
        "no seed in {from}..{} makes a tick with every kind of row",
        from + SEEDS_SEARCHED
    );
}

/// Whether it goes from one chunk into another.
fn goes_over(write: &CreatureWrite) -> bool {
    let to = write.now.as_ref().map(|(chunk, _)| chunk);
    to.is_some_and(|to| write.from.iter().any(|from| from != to))
}

/// 300 more (`cargo nextest run -p game_persistence --run-ignored only kills_at_many`).
#[test]
#[ignore = "long: 300 kills"]
fn kills_at_many_seeded_moments() {
    for seed in 1_000..1_300 {
        kill_and_check(seed);
    }
}
