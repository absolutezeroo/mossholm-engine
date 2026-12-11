//! Step S4b-6c: a model of chunks' life on the server, run against a fake writer. Random
//! sequences explore, edit, run ticks (the real `ChunkSaves` and its checkpoint scheduler),
//! let the writer commit or fail requests one at a time, deliver its replies, and try to
//! unload (the real `may_unload`). The fake writer keeps what a real one commits (checkpoints
//! replace a chunk and delete its journal; rows append), halts its journal at the first failed
//! commit like the real one (every later `CommitTick` is `JournalHalted`: they assume the
//! failed one committed), and reads chunks back with the real `restore`. Checked after every
//! step:
//!
//! - an unloaded chunk is never unconfirmed (a load would read older bytes);
//! - an unload loses nothing: what the database (or, never saved, the generator) gives back
//!   is exactly what was in memory, blocks and revision;
//! - a batch never holds two checkpoints of one chunk, nor a checkpoint at another revision
//!   than the tick's last edit of the chunk (the writer refuses both), nor journal rows of a
//!   chunk with no checkpoint (the loader would quarantine it);
//! - a crash keeps every confirmed save: the database holds each chunk at least at the
//!   revision its last confirmed request carried, and a loaded chunk with nothing unconfirmed
//!   and a checkpoint (`is_on_disk`) reads back exactly as it is in memory;
//! - every read back passes the real loader's checks (`StoredChunk::check`: journal rows in
//!   revision sequence, bounded): the loader would never quarantine a saved chunk.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use game_persistence::{
    ChunkKey, DbError, Outcome, Reply, Request, RequestId, SendError, StoredChunk, TickBatch,
};
use game_protocol::WorldToClient;
use game_sim::Tick;
use game_voxel::{BlockId, ChunkPos, ChunkRevision, ChunkStorage, LocalPos};
use proptest::prelude::*;

use super::super::acquire::restore;
use super::super::save::SaveSchedule;
use super::super::unload::may_unload;
use super::super::{ChunkMessages, ChunkSaves, EditRecord, chunk_payload};

/// Chunks `x = 0..CHUNKS` on one row.
const CHUNKS: i32 = 3;
/// Small, so that the threshold checkpoint, the scheduler's classes, a full queue and the
/// unload wait cap all happen in short sequences.
const CHECKPOINT_EDITS: usize = 3;
const QUEUE: usize = 2;
const MAX_WAITS: usize = 2;
const SCHEDULE_BUDGET: usize = 2;
const AGE_TICKS: u32 = 3;
const MAX_JOURNAL_ROWS: usize = 4;
const BLOCK_COUNT: usize = 64;
/// What the generator gives every chunk.
const GENERATED: BlockId = BlockId(1);

fn chunk(x: i32) -> ChunkPos {
    ChunkPos::new(x, 0, 0)
}

fn key(pos: ChunkPos) -> ChunkKey {
    ChunkKey::of(pos).unwrap()
}

/// The cells edits touch.
fn cell(i: usize) -> LocalPos {
    match i {
        0 => LocalPos::new(1, 1, 1),
        1 => LocalPos::new(2, 1, 1),
        _ => LocalPos::new(3, 1, 1),
    }
    .unwrap()
}

/// The cells compared: those edits touch, and one they never do.
fn compared() -> [LocalPos; 4] {
    [cell(0), cell(1), cell(2), LocalPos::new(9, 9, 9).unwrap()]
}

#[derive(Clone, Debug)]
enum Action {
    /// A stream wants the chunk: loaded from the database, else generated (explored).
    Explore(i32),
    /// An accepted edit (when the saves accept edits and the chunk is loaded).
    Edit { x: i32, cell: usize, block: u16 },
    /// The end of a tick: `commit_chunk_saves`.
    Tick,
    /// The writer commits its oldest request.
    Commit,
    /// The writer fails its oldest request (nothing of it is written).
    Fail,
    /// The tick drains the writer's replies.
    Drain,
    /// The unload sweep finds the chunk idle past its delay.
    Unload(i32),
}

fn action() -> impl Strategy<Value = Action> {
    prop_oneof![
        4 => (0..CHUNKS).prop_map(Action::Explore),
        8 => (0..CHUNKS, 0..3_usize, 2..6_u16).prop_map(|(x, cell, block)| Action::Edit {
            x,
            cell,
            block
        }),
        6 => Just(Action::Tick),
        6 => Just(Action::Commit),
        1 => Just(Action::Fail),
        4 => Just(Action::Drain),
        6 => (0..CHUNKS).prop_map(Action::Unload),
    ]
}

#[derive(Default)]
struct Model {
    saves: ChunkSaves,
    /// Loaded chunks: their blocks and revision.
    memory: BTreeMap<ChunkPos, (ChunkStorage, ChunkRevision)>,
    /// Loaded chunks edited since loaded (`ChunkResidency::modified`).
    modified: BTreeSet<ChunkPos>,
    /// What the writer committed.
    disk: BTreeMap<ChunkKey, StoredChunk>,
    /// A commit failed: the writer refuses every later one.
    journal_halted: bool,
    /// Requests sent, oldest first, at most [`QUEUE`].
    queue: VecDeque<(RequestId, TickBatch)>,
    /// Replies not drained yet.
    replies: Vec<Reply>,
    next_id: u64,
    tick: u32,
    /// For each request, the revision it saves of each chunk.
    carried: BTreeMap<RequestId, BTreeMap<ChunkPos, ChunkRevision>>,
    /// The newest revision of each chunk a drained `TickCommitted` confirmed.
    confirmed: BTreeMap<ChunkPos, ChunkRevision>,
}

impl Model {
    fn apply(&mut self, action: &Action) {
        match *action {
            Action::Explore(x) => self.explore(chunk(x)),
            Action::Edit { x, cell: i, block } => self.edit(chunk(x), cell(i), BlockId(block)),
            Action::Tick => self.end_tick(),
            Action::Commit => {
                if let Some((id, batch)) = self.queue.pop_front() {
                    let result = if self.journal_halted {
                        Err(DbError::JournalHalted)
                    } else {
                        self.commit(&batch);
                        Ok(Outcome::TickCommitted(Vec::new()))
                    };
                    self.replies.push(Reply { id, result });
                }
            }
            Action::Fail => {
                if let Some((id, _)) = self.queue.pop_front() {
                    // Rolled back, and the journal halts.
                    self.journal_halted = true;
                    self.replies.push(Reply {
                        id,
                        result: Err(DbError::JournalHalted),
                    });
                }
            }
            Action::Drain => {
                for reply in std::mem::take(&mut self.replies) {
                    let carried = self.carried.remove(&reply.id).unwrap_or_default();
                    if reply.result.is_ok() {
                        for (pos, revision) in carried {
                            let newest = self.confirmed.entry(pos).or_insert(revision);
                            newest.0 = newest.0.max(revision.0);
                        }
                    }
                    assert!(self.saves.on_reply(&reply), "a reply to our commit");
                }
            }
            Action::Unload(x) => self.unload(chunk(x)),
        }
    }

    fn explore(&mut self, pos: ChunkPos) {
        if self.memory.contains_key(&pos) {
            return;
        }
        match self.disk.get(&key(pos)) {
            Some(stored) => {
                let rows = stored.edits.len();
                let loaded = read_back(pos, stored);
                self.memory.insert(pos, loaded);
                self.saves.mark_on_disk(pos, rows);
            }
            None => {
                self.memory
                    .insert(pos, (ChunkStorage::Uniform(GENERATED), ChunkRevision(0)));
                self.saves.mark_explored(pos);
            }
        }
    }

    fn edit(&mut self, pos: ChunkPos, local: LocalPos, block: BlockId) {
        if !self.saves.accepts_edits() {
            return;
        }
        let Some((storage, revision)) = self.memory.get_mut(&pos) else {
            return;
        };
        self.modified.insert(pos);
        storage.set(local, block);
        *revision = ChunkRevision(revision.0.wrapping_add(1));
        let record = EditRecord {
            pos: pos.block(local),
            revision: *revision,
            block,
        };
        self.saves
            .record([record], CHECKPOINT_EDITS, Tick(self.tick));
    }

    fn end_tick(&mut self) {
        let messages = ChunkMessages(
            self.memory
                .iter()
                .map(|(&pos, (storage, revision))| {
                    let message = WorldToClient::ChunkData {
                        pos,
                        revision: *revision,
                        payload: chunk_payload(storage).unwrap(),
                    };
                    (pos, message)
                })
                .collect(),
        );
        let schedule = SaveSchedule {
            budget: SCHEDULE_BUDGET,
            age_ticks: AGE_TICKS,
            max_journal_rows: MAX_JOURNAL_ROWS,
            now: Tick(self.tick),
        };
        let Model {
            saves,
            queue,
            next_id,
            carried,
            ..
        } = self;
        #[expect(
            clippy::result_large_err,
            reason = "a full queue gives the whole request back (`SendError::Full`) so the tick keeps its batch: boxing it would allocate every tick for nothing"
        )]
        saves.send_with(&messages, schedule, |request| {
            let Request::CommitTick(batch) = request else {
                panic!("only tick commits")
            };
            if queue.len() >= QUEUE {
                check_batch(&batch);
                return Err(SendError::Full(Request::CommitTick(batch)));
            }
            *next_id += 1;
            let id = RequestId(*next_id);
            // Every batch the tick makes, sent or not, committed or not.
            check_batch(&batch);
            carried.insert(id, saved_revisions(&batch));
            queue.push_back((id, batch));
            Ok(id)
        });
        self.tick += 1;
    }

    /// The writer commits `batch` in one transaction, after checking what the real one
    /// refuses or the loader would quarantine.
    fn commit(&mut self, batch: &TickBatch) {
        let checkpointed: BTreeSet<ChunkKey> = batch
            .checkpoints
            .iter()
            .map(|checkpoint| checkpoint.chunk)
            .collect();
        for edit in &batch.edits {
            assert!(
                self.disk.contains_key(&edit.chunk) || checkpointed.contains(&edit.chunk),
                "journal rows of a chunk with no checkpoint"
            );
            if let Some(stored) = self.disk.get_mut(&edit.chunk) {
                stored.edits.push(edit.clone());
            }
        }
        // Each checkpoint holds the chunk at the end of the tick: it replaces the chunk and
        // deletes its journal.
        for checkpoint in &batch.checkpoints {
            self.disk.insert(
                checkpoint.chunk,
                StoredChunk {
                    revision: checkpoint.revision,
                    blob: checkpoint.blob.clone(),
                    edits: Vec::new(),
                },
            );
        }
    }

    fn unload(&mut self, pos: ChunkPos) {
        let Some((storage, revision)) = self.memory.get(&pos) else {
            return;
        };
        let modified = self.modified.contains(&pos);
        if !may_unload(&mut self.saves, pos, modified, MAX_WAITS) {
            return;
        }
        // What a later load gives back must be what is in memory.
        let (back, back_revision) = match self.disk.get(&key(pos)) {
            Some(stored) => read_back(pos, stored),
            None => {
                assert!(!modified, "{pos:?}: edited, unloaded, never saved");
                (ChunkStorage::Uniform(GENERATED), ChunkRevision(0))
            }
        };
        assert_eq!(
            back_revision, *revision,
            "{pos:?}: unloaded at another revision"
        );
        assert!(
            same_blocks(&back, storage),
            "{pos:?}: blocks lost at unload"
        );
        self.memory.remove(&pos);
        self.modified.remove(&pos);
        self.saves.forget(pos);
    }

    fn check(&self) {
        for x in 0..CHUNKS {
            let pos = chunk(x);
            if !self.memory.contains_key(&pos) {
                assert!(
                    !self.saves.is_unconfirmed(pos),
                    "{pos:?}: unloaded while unconfirmed"
                );
            }
        }
        // `is_on_disk` with nothing unconfirmed means every edit is on disk: a crash now
        // reads the chunk back exactly as it is in memory, blocks and revision.
        for (&pos, (storage, revision)) in &self.memory {
            if self.saves.is_unconfirmed(pos) || !self.saves.is_on_disk(pos) {
                continue;
            }
            let stored = self
                .disk
                .get(&key(pos))
                .unwrap_or_else(|| panic!("{pos:?}: on disk and confirmed, not in the database"));
            let (back, back_revision) = read_back(pos, stored);
            assert_eq!(
                back_revision, *revision,
                "{pos:?}: confirmed at another revision"
            );
            assert!(
                same_blocks(&back, storage),
                "{pos:?}: confirmed with other blocks"
            );
        }
        // A crash now: the database holds every confirmed save.
        for (&pos, &revision) in &self.confirmed {
            let stored = self
                .disk
                .get(&key(pos))
                .unwrap_or_else(|| panic!("{pos:?}: confirmed, not on disk"));
            let on_disk = stored
                .edits
                .last()
                .map_or(stored.revision, |edit| edit.revision);
            assert!(
                on_disk.0 >= revision.0,
                "{pos:?}: confirmed at {revision:?}, on disk at {on_disk:?}"
            );
        }
    }
}

/// What a load of `pos` gives back from `stored`: the real loader's checks
/// (`StoredChunk::check`: journal rows in revision sequence, bounded), then the real
/// `restore`. A chunk the loader would quarantine fails the property.
fn read_back(pos: ChunkPos, stored: &StoredChunk) -> (ChunkStorage, ChunkRevision) {
    stored
        .check(key(pos))
        .unwrap_or_else(|error| panic!("{pos:?} would be quarantined: {error}"));
    let (storage, message) = restore(pos, stored.clone(), BLOCK_COUNT).unwrap();
    let WorldToClient::ChunkData { revision, .. } = message else {
        panic!("a chunk message")
    };
    (storage, revision)
}

/// Every cell [`compared`] of `a` and `b` is the same block.
fn same_blocks(a: &ChunkStorage, b: &ChunkStorage) -> bool {
    compared()
        .into_iter()
        .all(|local| a.get(local) == b.get(local))
}

/// Checks what the real writer refuses in a batch: two checkpoints of one chunk, or a
/// checkpoint at another revision than the tick's last edit of the chunk.
fn check_batch(batch: &TickBatch) {
    let mut checkpointed = BTreeSet::new();
    for checkpoint in &batch.checkpoints {
        assert!(
            checkpointed.insert(checkpoint.chunk),
            "two checkpoints of one chunk in a batch"
        );
        if let Some(last) = batch
            .edits
            .iter()
            .rfind(|edit| edit.chunk == checkpoint.chunk)
        {
            assert_eq!(
                last.revision, checkpoint.revision,
                "a checkpoint at another revision than the tick's last edit"
            );
        }
    }
}

/// The revision `batch` saves of each chunk: its checkpoint's, else its last row's.
fn saved_revisions(batch: &TickBatch) -> BTreeMap<ChunkPos, ChunkRevision> {
    let mut saved = BTreeMap::new();
    let pos_of = |wanted: ChunkKey| (0..CHUNKS).map(chunk).find(|&pos| key(pos) == wanted);
    for edit in &batch.edits {
        if let Some(pos) = pos_of(edit.chunk) {
            saved.insert(pos, edit.revision);
        }
    }
    for checkpoint in &batch.checkpoints {
        if let Some(pos) = pos_of(checkpoint.chunk) {
            saved.insert(pos, checkpoint.revision);
        }
    }
    saved
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Any sequence of explorations, edits, ticks, writer commits and failures, reply drains
    /// and unload attempts keeps the four properties of the module documentation.
    #[test]
    fn a_chunks_life_never_loses_a_confirmed_save(actions in prop::collection::vec(action(), 1..80)) {
        let mut model = Model::default();
        for action in &actions {
            model.apply(action);
            model.check();
        }
    }
}
