//! A model of chunks' life on the server, run against a fake writer. Random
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
//!
//! Players are in the same batches (the real `ChunkSaves` player rows and their
//! guards): they join (created, or loaded and joined again), move, are saved on an interval
//! and on leave. The fake writer applies their rows as the real one does and refuses what it
//! refuses (a join or a save at another session than the row's: `StaleSession`). Checked:
//!
//! - a join never loads a player while something of it is unconfirmed, and what it loads is
//!   exactly the last row recorded for it (a load never reads an older row, INV-28);
//! - one player entity per `PlayerId`, and a batch never holds a player created or joined
//!   twice, two saves of one player, or a save at another session than the one it starts in
//!   the tick (the writer refuses each, which halts every save);
//! - a crash keeps every confirmed player row.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use game_persistence::{
    ChunkKey, DbError, IdentityKey, NewPlayer, Outcome, PlayerJoin, PlayerSave, PlayerSession,
    PlayerSnapshot, RealmId, Reply, Request, RequestId, SendError, StoredChunk, StoredTimed,
    TickBatch,
};
use game_protocol::{PlayerId, WorldToClient};
use game_sim::Tick;
use game_voxel::{BlockId, ChunkPos, ChunkRevision, ChunkStorage, LocalPos, SubBlockPos};
use proptest::prelude::*;

use crate::mechanisms::EditRecord;
use crate::world::acquire::restore;
use crate::world::save::SaveSchedule;
use crate::world::unload::may_unload;
use crate::world::{ChunkMessages, ChunkSaves, chunk_payload};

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
/// What the generator gives every chunk.
const GENERATED: BlockId = BlockId(1);
/// Players `1..=PLAYERS`.
const PLAYERS: u32 = 2;

fn player(raw: u32) -> PlayerId {
    PlayerId::new(raw).unwrap()
}

/// A player standing at `x` (in 1/4096 block).
fn at(x: i32) -> PlayerSnapshot {
    PlayerSnapshot {
        realm: RealmId::MAIN,
        pos: SubBlockPos::new(x, 0, 0),
        yaw: 0,
        flying: false,
        noclip: false,
    }
}

fn chunk(x: i32) -> ChunkPos {
    ChunkPos::new(x, 0, 0)
}

fn key(pos: ChunkPos) -> ChunkKey {
    ChunkKey::main(pos).unwrap()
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
    /// A player's client connects (`advance_joins`).
    Join(u32),
    /// A player moves.
    Move { player: u32, x: i32 },
    /// A player's interval save.
    Save(u32),
    /// A player's client leaves (its leave save, then its session ends).
    Leave(u32),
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
        3 => (1..=PLAYERS).prop_map(Action::Join),
        4 => (1..=PLAYERS, -3..3_i32).prop_map(|(player, x)| Action::Move { player, x }),
        2 => (1..=PLAYERS).prop_map(Action::Save),
        2 => (1..=PLAYERS).prop_map(Action::Leave),
    ]
}

/// A player online: its session, where it stands, and what its last recorded save holds.
#[derive(Clone, Copy, Debug)]
struct Online {
    session: PlayerSession,
    now: PlayerSnapshot,
    last_saved: PlayerSnapshot,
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
    /// Players online (one entity each).
    online: BTreeMap<PlayerId, Online>,
    /// What the writer committed of each player: its session and state.
    player_disk: BTreeMap<PlayerId, (PlayerSession, PlayerSnapshot)>,
    /// The last row recorded for each player (its creation, join or save), sent or not.
    recorded: BTreeMap<PlayerId, (PlayerSession, PlayerSnapshot)>,
    /// For each request, the row it carries of each player.
    carried_players: BTreeMap<RequestId, BTreeMap<PlayerId, (PlayerSession, PlayerSnapshot)>>,
    /// The newest row of each player a drained `TickCommitted` confirmed.
    confirmed_players: BTreeMap<PlayerId, (PlayerSession, PlayerSnapshot)>,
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
                    let players = self.carried_players.remove(&reply.id).unwrap_or_default();
                    if reply.result.is_ok() {
                        for (pos, revision) in carried {
                            let newest = self.confirmed.entry(pos).or_insert(revision);
                            newest.0 = newest.0.max(revision.0);
                        }
                        // FIFO: a later request's row is newer.
                        self.confirmed_players.extend(players);
                    }
                    assert!(self.saves.on_reply(&reply), "a reply to our commit");
                }
            }
            Action::Unload(x) => self.unload(chunk(x)),
            Action::Join(raw) => self.join(player(raw)),
            Action::Move { player: raw, x } => {
                if let Some(online) = self.online.get_mut(&player(raw)) {
                    online.now = at(x);
                }
            }
            Action::Save(raw) => self.save(player(raw)),
            Action::Leave(raw) => {
                let id = player(raw);
                self.save(id);
                self.online.remove(&id);
            }
        }
    }

    /// A join: refuse-new, wait while unconfirmed, else load and create or join again.
    fn join(&mut self, id: PlayerId) {
        if self.online.contains_key(&id) || self.saves.halted() {
            return;
        }
        // The join waits: never a load now (a load would read an older row).
        if self.saves.is_player_unconfirmed(id) {
            return;
        }
        match self.player_disk.get(&id).copied() {
            None => {
                assert!(
                    !self.recorded.contains_key(&id),
                    "{id:?}: created, confirmed, missing from the database"
                );
                let row = NewPlayer {
                    player: id,
                    identity: IdentityKey::dev_client(u64::from(id.get())),
                    snapshot: at(0),
                };
                if !self.saves.record_new_player(row) {
                    return;
                }
                self.recorded.insert(id, (PlayerSession::FIRST, at(0)));
                self.online.insert(
                    id,
                    Online {
                        session: PlayerSession::FIRST,
                        now: at(0),
                        last_saved: at(0),
                    },
                );
            }
            Some((session, snapshot)) => {
                assert_eq!(
                    self.recorded.get(&id),
                    Some(&(session, snapshot)),
                    "{id:?}: the load reads another row than the last recorded"
                );
                let join = PlayerJoin::new(id, session).unwrap();
                if !self.saves.record_join(join) {
                    return;
                }
                self.recorded.insert(id, (join.to(), snapshot));
                self.online.insert(
                    id,
                    Online {
                        session: join.to(),
                        now: snapshot,
                        last_saved: snapshot,
                    },
                );
            }
        }
    }

    /// A save of an online player that moved since its last one.
    fn save(&mut self, id: PlayerId) {
        let Some(online) = self.online.get_mut(&id) else {
            return;
        };
        if online.now == online.last_saved {
            return;
        }
        let save = PlayerSave {
            player: id,
            session: online.session,
            snapshot: online.now,
        };
        if self.saves.record_player_save(save) {
            online.last_saved = online.now;
            self.recorded.insert(id, (online.session, online.now));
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
                self.saves.of_mut(RealmId::MAIN).mark_on_disk(pos, rows);
            }
            None => {
                self.memory
                    .insert(pos, (ChunkStorage::Uniform(GENERATED), ChunkRevision(0)));
                self.saves.of_mut(RealmId::MAIN).mark_explored(pos);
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
            second: game_voxel::BlockId::AIR,
            fluid: game_voxel::BlockId::AIR,
        };
        self.saves
            .of_mut(RealmId::MAIN)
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
                        parts: None,
                        sky: game_protocol::SkyMask::Open,
                        fluids: None,
                        biomes: game_protocol::ChunkBiomes::default(),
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
            clock: None,
        };
        let Model {
            saves,
            queue,
            next_id,
            carried,
            carried_players,
            recorded,
            ..
        } = self;
        saves.send_with(&messages, schedule, |request| {
            let Request::CommitTick(batch) = request else {
                panic!("only tick commits")
            };
            if queue.len() >= QUEUE {
                check_batch(&batch);
                return Err(SendError::Full(Box::new(Request::CommitTick(batch))));
            }
            *next_id += 1;
            let id = RequestId(*next_id);
            // Every batch the tick makes, sent or not, committed or not.
            check_batch(&batch);
            carried.insert(id, saved_revisions(&batch));
            carried_players.insert(id, player_rows(&batch, recorded));
            queue.push_back((id, batch));
            Ok(id)
        });
        self.tick += 1;
    }

    /// The writer commits `batch` in one transaction, after checking what the real one
    /// refuses or the loader would quarantine.
    fn commit(&mut self, batch: &TickBatch) {
        // The player rows, in the real writer's order and with its expectations (a row at
        // another session would be `StaleSession`, which halts every save).
        for row in &batch.new_players {
            assert!(
                self.player_disk
                    .insert(row.player, (PlayerSession::FIRST, row.snapshot))
                    .is_none(),
                "{:?} created twice",
                row.player
            );
        }
        for join in &batch.joins {
            let stored = self
                .player_disk
                .get_mut(&join.player())
                .unwrap_or_else(|| panic!("{:?}: a join without its row", join.player()));
            assert_eq!(stored.0, join.from(), "a join of a stale session");
            stored.0 = join.to();
        }
        for save in &batch.player_saves {
            let stored = self
                .player_disk
                .get_mut(&save.player)
                .unwrap_or_else(|| panic!("{:?}: a save without its row", save.player));
            assert_eq!(stored.0, save.session, "a save of a stale session");
            stored.1 = save.snapshot;
        }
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
                stored.edits.push(*edit);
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
                    parts: checkpoint.parts.clone(),
                    fluids: checkpoint.fluids.clone(),
                    timed: StoredTimed::default(),
                    edits: Vec::new(),
                    data: Default::default(),
                    work: Default::default(),
                    held: Default::default(),
                },
            );
        }
    }

    fn unload(&mut self, pos: ChunkPos) {
        let Some((storage, revision)) = self.memory.get(&pos) else {
            return;
        };
        let modified = self.modified.contains(&pos);
        if !may_unload(
            &mut self.saves.of_mut(RealmId::MAIN),
            pos,
            modified,
            MAX_WAITS,
        ) {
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
        self.saves.of_mut(RealmId::MAIN).forget(pos);
    }

    fn check(&self) {
        for x in 0..CHUNKS {
            let pos = chunk(x);
            if !self.memory.contains_key(&pos) {
                assert!(
                    !self.saves.of(RealmId::MAIN).is_unconfirmed(pos),
                    "{pos:?}: unloaded while unconfirmed"
                );
            }
        }
        // `is_on_disk` with nothing unconfirmed means every edit is on disk: a crash now
        // reads the chunk back exactly as it is in memory, blocks and revision.
        for (&pos, (storage, revision)) in &self.memory {
            if self.saves.of(RealmId::MAIN).is_unconfirmed(pos)
                || !self.saves.of(RealmId::MAIN).is_on_disk(pos)
            {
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
        // A crash now: the database holds every confirmed player row (or a newer one).
        for (&id, &(session, snapshot)) in &self.confirmed_players {
            let (on_disk, stored) = self
                .player_disk
                .get(&id)
                .copied()
                .unwrap_or_else(|| panic!("{id:?}: confirmed, not on disk"));
            assert!(
                on_disk >= session,
                "{id:?}: confirmed at session {session:?}, on disk at {on_disk:?}"
            );
            if on_disk == session && !self.saves.is_player_unconfirmed(id) {
                assert_eq!(stored, snapshot, "{id:?}: confirmed with another state");
            }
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
    let (cells, message) = restore(pos, stored.clone(), &crate::world::SavedBlocks::Any).unwrap();
    let WorldToClient::ChunkData { revision, .. } = message else {
        panic!("a chunk message")
    };
    (cells.blocks, revision)
}

/// Every cell [`compared`] of `a` and `b` is the same block.
fn same_blocks(a: &ChunkStorage, b: &ChunkStorage) -> bool {
    compared()
        .into_iter()
        .all(|local| a.get(local) == b.get(local))
}

/// Checks what the real writer refuses in a batch: two checkpoints of one chunk, or a
/// checkpoint at another revision than the tick's last edit of the chunk; a player created
/// or joined twice, saved twice, or saved at another session than the one it starts in the
/// tick.
fn check_batch(batch: &TickBatch) {
    let mut starts: BTreeMap<PlayerId, PlayerSession> = BTreeMap::new();
    for row in &batch.new_players {
        assert!(
            starts.insert(row.player, PlayerSession::FIRST).is_none(),
            "a player created twice in a batch"
        );
    }
    for join in &batch.joins {
        assert!(
            starts.insert(join.player(), join.to()).is_none(),
            "a player created or joined twice in a batch"
        );
    }
    let mut saved = BTreeSet::new();
    for save in &batch.player_saves {
        assert!(
            saved.insert(save.player),
            "two saves of a player in a batch"
        );
        if let Some(&start) = starts.get(&save.player) {
            assert_eq!(
                start, save.session,
                "a save at another session than its start"
            );
        }
    }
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

/// The row `batch` leaves of each player it touches: the last row recorded for it, since
/// every row recorded goes into the next batch (a join carries no state: it keeps the
/// stored one).
fn player_rows(
    batch: &TickBatch,
    recorded: &BTreeMap<PlayerId, (PlayerSession, PlayerSnapshot)>,
) -> BTreeMap<PlayerId, (PlayerSession, PlayerSnapshot)> {
    let touched = batch
        .new_players
        .iter()
        .map(|row| row.player)
        .chain(batch.joins.iter().map(|join| join.player()))
        .chain(batch.player_saves.iter().map(|save| save.player));
    touched
        .map(|id| {
            let row = recorded
                .get(&id)
                .copied()
                .unwrap_or_else(|| panic!("{id:?}: a row in a batch, none recorded"));
            (id, row)
        })
        .collect()
}

/// The revision `batch` saves of each chunk: its checkpoint's, else its last row's.
fn saved_revisions(batch: &TickBatch) -> BTreeMap<ChunkPos, ChunkRevision> {
    let mut saved = BTreeMap::new();
    for edit in &batch.edits {
        saved.insert(edit.chunk.pos(), edit.revision);
    }
    for checkpoint in &batch.checkpoints {
        saved.insert(checkpoint.chunk.pos(), checkpoint.revision);
    }
    saved
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Any sequence of explorations, edits, ticks, writer commits and failures, reply drains,
    /// unload attempts and players joining, moving, saved and leaving keeps the properties of
    /// the module documentation.
    #[test]
    fn a_chunks_life_never_loses_a_confirmed_save(actions in prop::collection::vec(action(), 1..80)) {
        let mut model = Model::default();
        for action in &actions {
            model.apply(action);
            model.check();
        }
    }
}
