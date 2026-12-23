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
//! players also carries a permission change (step D5-5b, a sequence of its own): a role set,
//! replaced or cleared, a grant given, renewed or revoked, by the console or a player,
//! always valid. A tick with edits also sets or deletes a stored sky row (ADR 0042 step L5, a
//! sequence of its own) of a chunk it edits, compared through the real sky load, and sets or
//! deletes the stored surface (ADR 0046 step L3, a sequence of its own) of that chunk's
//! column, compared through the real surface load and the table's row count; and it sets or deletes
//! the records (ADR 0053, a sequence of its own) of a few cells of a chunk it edits, and says when
//! that chunk left the loaded world or that it is back, compared through the real chunk load. Every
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
//! - every player of the model after `acked` ticks is there, its session never behind;
//! - the database is exactly the model after `N` ticks for some `N` with
//!   `acked <= N <= sent`, chunks, players and clock at the **same** `N`: every block of every chunk
//!   and its revision, as many chunks as the model saved, and every player (its id, identity,
//!   session and snapshot, read through `PlayerLoads` as the server does) and no other
//!   (`player` and `player_identity` rows counted), and its roles, grants and audit rows at
//!   that same `N` (step D5-5b): whole ticks, in order, none lost once
//!   acknowledged (WAL makes a commit durable across a process crash whatever `synchronous`
//!   says).
//!
//! What random kills cannot do: choose their moment. The seed sets when the parent kills,
//! not where the child is then, so a failure names its seed but may not reproduce; and a kill
//! lands inside a transaction's few milliseconds only by chance. So the child can also stop
//! at an exact kill point (step S4b-9b, `game_persistence::failpoints`, enabled for this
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
    Checkpoint, ChunkBlob, ChunkKey, DbClient, DbSettings, IdentityKey, IdentityProvider,
    JournalEdit, NewPlayer, OpenInfo, Outcome, PlayerJoin, PlayerLookup, PlayerSave, PlayerSession,
    PlayerSnapshot, Request, SendError, StoredPlayer, TickBatch, WorldDb, failpoints,
};
use game_persistence::{ColumnKey, SURFACE_COLUMNS, SkyRow, SkyWrite, SurfaceEntry, SurfaceWrite};
use game_persistence::{PermissionActor, PermissionChange, StoredCapability, StoredGrants};
use game_persistence::{StoredTimed, TimedRecord, TimedRelease, TimedWrite};
use game_protocol::{ChunkPayload, EncodedChunk, PlayerId};
use game_voxel::{
    BlockId, ChunkPos, ChunkRevision, ChunkStorage, ColumnMask, LocalPos, SubBlockPos, Top,
    WORLD_MAX_Y, WORLD_MIN_Y,
};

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
const POINTS: [(&str, bool); 4] = [
    (TICK_EDITS_WRITTEN, false),
    (TICK_CHUNKS_WRITTEN, false),
    (TICK_BEFORE_COMMIT, false),
    (TICK_COMMITTED, true),
];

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
    /// Its second layer (step M5): the second part of each cell, air for a single block.
    parts: ChunkStorage,
    /// Its fluid layer (step W5), air for none.
    fluids: ChunkStorage,
    revision: ChunkRevision,
    /// A checkpoint of it is in the database.
    saved: bool,
    /// Journal rows since its last checkpoint.
    rows: usize,
}

/// One player of the model: its identity and what the database holds of it (id, session,
/// snapshot), as a load answers it.
struct ModelPlayer {
    identity: IdentityKey,
    stored: StoredPlayer,
    /// Its stored role and grants (step D5-5b), as the permission tables hold them.
    role: Option<String>,
    grants: BTreeMap<String, Option<i64>>,
}

/// What the cells of a chunk of the model keep of their processes, and when it left the world.
#[derive(Clone, Default)]
struct ModelTimed {
    cells: BTreeMap<LocalPos, TimedRecord>,
    released: Option<u64>,
}

impl ModelTimed {
    /// As a load answers it: nothing at all of a chunk without a cell.
    fn stored(&self) -> StoredTimed {
        if self.cells.is_empty() {
            return StoredTimed::default();
        }
        StoredTimed {
            cells: self
                .cells
                .iter()
                .map(|(&at, &record)| (at, record))
                .collect(),
            released: self.released,
            unreadable: 0,
        }
    }
}

/// Roles and capabilities the workload's permission changes use.
const ROLES: [&str; 3] = ["moderator", "admin", "builder"];
const CAPABILITIES: [&str; 3] = ["mossholm.fly", "mossholm.teleport", "mymod.warp.use"];

/// The workload: what the database holds after each tick, and each tick's batch.
struct Workload {
    rng: Rng,
    chunks: Vec<ModelChunk>,
    /// The players' own sequence: the chunk part draws only from `rng`, so it is the same as
    /// before players were added, whatever they do.
    player_rng: Rng,
    /// Created so far, in id order.
    players: Vec<ModelPlayer>,
    /// How many it creates in all.
    planned_players: usize,
    /// The next id to give (`OpenInfo::next_player` of a new world).
    next_player: PlayerId,
    /// The permission changes' own sequence (step D5-5b): the chunk and player parts draw
    /// the same numbers as before they were added.
    permission_rng: Rng,
    /// Rows of `permission_audit`: one per change.
    audit_rows: i64,
    /// The second parts' own sequence (step M5): the other parts draw the same numbers as
    /// before it was added.
    parts_rng: Rng,
    /// The fluids' own sequence (step W5), for the same reason.
    fluids_rng: Rng,
    /// The stored sky rows' own sequence (ADR 0042 step L5), and each chunk's row.
    sky_rng: Rng,
    sky: Vec<Option<SkyRow>>,
    /// The stored surfaces' own sequence (ADR 0046 step L3), and each chunk column's row (the
    /// workload's chunks are one a column).
    surface_rng: Rng,
    surface: Vec<Option<Vec<SurfaceEntry>>>,
    /// The records' own sequence (ADR 0053), and what each chunk's cells keep.
    timed_rng: Rng,
    timed: Vec<ModelTimed>,
    /// The world's clock (ADR 0052), and its own sequence.
    clock_rng: Rng,
    clock: u64,
}

impl Workload {
    fn new(seed: u64) -> Self {
        let chunk = ModelChunk {
            storage: ChunkStorage::Uniform(GENERATED),
            parts: ChunkStorage::Uniform(BlockId::AIR),
            fluids: ChunkStorage::Uniform(BlockId::AIR),
            revision: ChunkRevision(0),
            saved: false,
            rows: 0,
        };
        let mut player_rng = Rng(seed ^ 0x504C_4159_4552);
        let planned_players =
            (MIN_PLAYERS + player_rng.below(MAX_PLAYERS - MIN_PLAYERS + 1)) as usize;
        Self {
            rng: Rng(seed),
            chunks: vec![chunk; CHUNKS as usize],
            player_rng,
            players: Vec::new(),
            planned_players,
            next_player: PlayerId::FIRST,
            permission_rng: Rng(seed ^ 0x5045_524D_4953),
            audit_rows: 0,
            parts_rng: Rng(seed ^ 0x0050_4152_5453),
            fluids_rng: Rng(seed ^ 0x464C_5549_4453),
            sky_rng: Rng(seed ^ 0x0053_4B59),
            sky: vec![None; CHUNKS as usize],
            surface_rng: Rng(seed ^ 0x5355_5246),
            surface: vec![None; CHUNKS as usize],
            timed_rng: Rng(seed ^ 0x0054_494D_4544),
            timed: vec![ModelTimed::default(); CHUNKS as usize],
            clock_rng: Rng(seed ^ 0x0043_4C4F_434B),
            clock: 0,
        }
    }

    /// The next tick's batch, applied to the model: its players, then (unless the tick
    /// carries players only) its blocks. Never empty, so every tick passes every kill point.
    fn next_batch(&mut self) -> TickBatch {
        self.clock += self.clock_rng.below(4);
        let mut batch = TickBatch {
            clock: Some(self.clock),
            ..TickBatch::default()
        };
        self.next_players(&mut batch);
        self.next_permissions(&mut batch);
        let has_players = !batch.new_players.is_empty()
            || !batch.joins.is_empty()
            || !batch.player_saves.is_empty();
        // A tick in which no block changed, but players did.
        if has_players && self.player_rng.below(8) == 0 {
            return batch;
        }
        self.next_chunks(&mut batch);
        self.next_sky(&mut batch);
        self.next_surface(&mut batch);
        self.next_timed(&mut batch);
        batch
    }

    /// The tick's records (ADR 0053, on their own sequence): in a tick with edits, up to four cells
    /// of the first chunk it edited each get a record or lose theirs, and that chunk leaves the
    /// world or is back in it; as the server, at most one write per cell and one per chunk.
    fn next_timed(&mut self, batch: &mut TickBatch) {
        let rng = &mut self.timed_rng;
        let Some(first) = batch.edits.first() else {
            return;
        };
        let chunk = first.chunk;
        let model = &mut self.timed[chunk.pos().x as usize];
        let cells: BTreeSet<u64> = (0..rng.below(5)).map(|_| rng.below(CELLS)).collect();
        for index in cells {
            let local = local(index);
            let record = (rng.below(3) != 0).then(|| TimedRecord {
                anchor: rng.below(self.clock + 1),
                progress: rng.below(1 << 40),
                speed: rng.next() as u16,
                seed: rng.next(),
            });
            match record {
                Some(record) => model.cells.insert(local, record),
                None => model.cells.remove(&local),
            };
            batch.timed.push(TimedWrite {
                chunk,
                local,
                record,
            });
        }
        if rng.below(2) == 0 {
            model.released = (rng.below(2) == 0).then_some(self.clock);
            batch.released.push(TimedRelease {
                chunk,
                at: model.released,
            });
        }
    }

    /// The tick's stored surface (ADR 0046 step L3, on its own sequence): in a tick with
    /// edits, the column of the first chunk it edited gets its row set (1 to 8 random block
    /// columns, sorted, any height of the world, any block) or, when it has one, now and then
    /// deleted; as the server, at most one write per column.
    fn next_surface(&mut self, batch: &mut TickBatch) {
        let rng = &mut self.surface_rng;
        let Some(first) = batch.edits.first() else {
            return;
        };
        let x = first.chunk.pos().x;
        let model = &mut self.surface[x as usize];
        let entries = if model.is_some() && rng.below(3) == 0 {
            Vec::new()
        } else {
            let count = 1 + rng.below(8);
            let indices: BTreeSet<u16> = (0..count)
                .map(|_| rng.below(u64::from(SURFACE_COLUMNS)) as u16)
                .collect();
            let heights = (WORLD_MAX_Y - WORLD_MIN_Y) as u64;
            indices
                .into_iter()
                .map(|index| SurfaceEntry {
                    index,
                    top: Top {
                        height: (WORLD_MIN_Y + rng.below(heights) as i32) as i16,
                        block: BlockId(rng.below(16) as u16),
                    },
                })
                .collect()
        };
        *model = (!entries.is_empty()).then(|| entries.clone());
        batch
            .surface
            .push(SurfaceWrite::new(ColumnKey::of_chunk(first.chunk), entries).unwrap());
    }

    /// The tick's sky rows (ADR 0042 step L5, on their own sequence): in a tick with edits,
    /// the first chunk it edited gets its row set (random masks) or, when it has one, now and
    /// then deleted; as the server, at most one write per chunk.
    fn next_sky(&mut self, batch: &mut TickBatch) {
        let rng = &mut self.sky_rng;
        let Some(first) = batch.edits.first() else {
            return;
        };
        let x = first.chunk.pos().x;
        let model = &mut self.sky[x as usize];
        let row = if model.is_some() && rng.below(3) == 0 {
            None
        } else {
            let mask =
                |rng: &mut Rng| ColumnMask::from_rows(std::array::from_fn(|_| rng.next() as u32));
            Some(SkyRow {
                columns: mask(rng),
                generated: mask(rng),
            })
        };
        *model = row;
        batch.sky.push(SkyWrite {
            chunk: first.chunk,
            row,
        });
    }

    /// The tick's player rows, valid as the server's: a join now and then (the session one
    /// further), a creation until the planned count (after the joins, so a player never joins
    /// in the tick that creates it), then at most one save per player, at the session it ends
    /// the tick in.
    fn next_players(&mut self, batch: &mut TickBatch) {
        let rng = &mut self.player_rng;
        for model in &mut self.players {
            if rng.below(12) == 0 {
                let join = PlayerJoin::new(model.stored.player, model.stored.session).unwrap();
                model.stored.session = join.to();
                batch.joins.push(join);
            }
        }
        if self.players.len() < self.planned_players && rng.below(8) == 0 {
            let player = self.next_player;
            self.next_player = player.next().unwrap();
            // Unique per player: its id in the high half.
            let identity =
                IdentityKey::dev_client((u64::from(player.get()) << 32) | rng.below(1 << 32));
            let snapshot = snapshot(rng);
            batch.new_players.push(NewPlayer {
                player,
                identity: identity.clone(),
                snapshot,
            });
            self.players.push(ModelPlayer {
                identity,
                stored: StoredPlayer {
                    player,
                    session: PlayerSession::FIRST,
                    snapshot,
                    grants: StoredGrants::default(),
                },
                role: None,
                grants: BTreeMap::new(),
            });
        }
        // Interval and leave saves: the newest snapshot of the tick.
        for model in &mut self.players {
            if rng.below(3) == 0 {
                model.stored.snapshot = snapshot(rng);
                batch.player_saves.push(PlayerSave {
                    player: model.stored.player,
                    session: model.stored.session,
                    snapshot: model.stored.snapshot,
                });
            }
        }
    }

    /// Now and then a change of one player's role or grants, valid as the server's: a role set
    /// or replaced, cleared only when stored, a grant (with an end or not) given or renewed,
    /// revoked only when held; by the console or by the first player. It may name a player
    /// created this tick (written after its row). Rides a tick that has other rows too, so the
    /// tick count stays readable from the chunks and players.
    fn next_permissions(&mut self, batch: &mut TickBatch) {
        let rng = &mut self.permission_rng;
        if self.players.is_empty() || rng.below(3) != 0 {
            return;
        }
        let index = rng.below(self.players.len() as u64) as usize;
        let actor = if rng.below(2) == 0 {
            PermissionActor::Console
        } else {
            PermissionActor::Player(self.players[0].stored.player)
        };
        let model = &mut self.players[index];
        let target = model.stored.player;
        let change = match rng.below(4) {
            1 if model.role.is_some() => {
                model.role = None;
                PermissionChange::ClearRole { actor, target }
            }
            3 if !model.grants.is_empty() => {
                let held = rng.below(model.grants.len() as u64) as usize;
                let capability = model.grants.keys().nth(held).unwrap().clone();
                model.grants.remove(&capability);
                PermissionChange::Revoke {
                    actor,
                    target,
                    capability,
                }
            }
            0 | 1 => {
                let role = ROLES[rng.below(ROLES.len() as u64) as usize].to_owned();
                model.role = Some(role.clone());
                PermissionChange::SetRole {
                    actor,
                    target,
                    role,
                }
            }
            _ => {
                let capability =
                    CAPABILITIES[rng.below(CAPABILITIES.len() as u64) as usize].to_owned();
                let expires_ms = (rng.below(2) == 0).then(|| rng.below(1 << 40) as i64);
                model.grants.insert(capability.clone(), expires_ms);
                PermissionChange::Grant {
                    actor,
                    target,
                    capability,
                    expires_ms,
                }
            }
        };
        // What a load answers: the role, the grants by name (step D5-5b2).
        model.stored.grants = StoredGrants {
            role: model.role.clone(),
            capabilities: model
                .grants
                .iter()
                .map(|(name, expires_ms)| StoredCapability {
                    name: name.clone(),
                    expires_ms: *expires_ms,
                })
                .collect(),
        };
        batch.permissions.push(change);
        self.audit_rows += 1;
    }

    /// The tick's chunk rows (draws only from `rng`).
    fn next_chunks(&mut self, batch: &mut TickBatch) {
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
            // One edit in four leaves a second part (the journal stores ids, never the rule
            // of which pairs exist: that is the server's).
            let second = if self.parts_rng.below(4) == 0 {
                BlockId(8 + self.parts_rng.below(3) as u16)
            } else {
                BlockId::AIR
            };
            // One change in three leaves a fluid, the others none (a dried cell too).
            let fluid = if self.fluids_rng.below(3) == 0 {
                BlockId(16 + self.fluids_rng.below(4) as u16)
            } else {
                BlockId::AIR
            };
            let chunk = &mut self.chunks[x];
            chunk.storage.set(local, block);
            chunk.parts.set(local, second);
            chunk.fluids.set(local, fluid);
            chunk.revision = ChunkRevision(chunk.revision.0.wrapping_add(1));
            chunk.rows += 1;
            batch.edits.push(JournalEdit {
                chunk: key(x as i32),
                revision: chunk.revision,
                local,
                block,
                second,
                fluid,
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
            batch.checkpoints.push(checkpoint(
                key(x as i32),
                chunk.revision,
                &chunk.storage,
                [&chunk.parts, &chunk.fluids],
            ));
            chunk.saved = true;
            chunk.rows = 0;
        }
    }
}

/// A snapshot anywhere in the `i32` range, any yaw, flying or not, noclipping or not.
fn snapshot(rng: &mut Rng) -> PlayerSnapshot {
    PlayerSnapshot {
        pos: SubBlockPos::new(rng.next() as i32, rng.next() as i32, rng.next() as i32),
        yaw: rng.next() as u16,
        flying: rng.below(2) == 1,
        noclip: rng.below(2) == 1,
    }
}

fn checkpoint(
    chunk: ChunkKey,
    revision: ChunkRevision,
    storage: &ChunkStorage,
    layers: [&ChunkStorage; 2],
) -> Checkpoint {
    let blob = |storage: &ChunkStorage| {
        let payload = match storage {
            ChunkStorage::Uniform(block) => ChunkPayload::Uniform(*block),
            _ => ChunkPayload::Encoded(
                EncodedChunk::try_from(storage.encode_compressed().unwrap()).unwrap(),
            ),
        };
        ChunkBlob::from_payload(&payload).unwrap()
    };
    // As the server: a layer of air only is no layer.
    let [parts, fluids] = layers.map(|layer| {
        let mut compact = layer.clone();
        compact.compact();
        (compact != ChunkStorage::Uniform(BlockId::AIR)).then(|| blob(&compact))
    });
    Checkpoint {
        chunk,
        revision,
        blob: blob(storage),
        parts,
        fluids,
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
        info: OpenInfo { next_player, .. },
        ..
    } = WorldDb::open(&Path::new(dir).join("world.sqlite"), settings).unwrap();
    // The workload gives ids from a new world's floor up.
    assert_eq!(next_player, Some(PlayerId::FIRST));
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

/// What a check reads of a killed child's database.
struct Found {
    /// Each chunk: its blocks and revision (`None`: never saved).
    chunks: Vec<Option<([ChunkStorage; 3], ChunkRevision)>>,
    /// Rows of the `chunk` table.
    saved: i64,
    /// Each identity of `player_identity` and what a load of it answers, in player id order.
    players: Vec<(IdentityKey, StoredPlayer)>,
    /// Rows of the `player` table.
    player_rows: i64,
    /// Every `player_role` row (player, role), in player order.
    roles: Vec<(i64, String)>,
    /// Every `player_capability` row (player, capability, end), in key order.
    grants: Vec<(i64, String, Option<i64>)>,
    /// Rows of `permission_audit`.
    audit_rows: i64,
    /// Each chunk's stored sky row, as a sky load of its column answers it.
    sky: Vec<Option<SkyRow>>,
    /// Each chunk column's stored surface, as a surface load answers it.
    surface: Vec<Option<Vec<SurfaceEntry>>>,
    /// Rows of `column_surface`.
    surface_rows: i64,
    /// What each chunk's cells keep, as its load answers it (`None`: never saved).
    timed: Vec<Option<StoredTimed>>,
    /// The world's clock, as a restarted server reads it.
    clock: u64,
}

/// Whether the permission tables are the model's (step D5-5b): roles, grants and as many
/// audit rows as changes.
fn same_permissions(workload: &Workload, found: &Found) -> bool {
    let roles: Vec<(i64, String)> = workload
        .players
        .iter()
        .filter_map(|model| {
            let role = model.role.clone()?;
            Some((i64::from(model.stored.player.get()), role))
        })
        .collect();
    let grants: Vec<(i64, String, Option<i64>)> = workload
        .players
        .iter()
        .flat_map(|model| {
            model.grants.iter().map(|(capability, end)| {
                (
                    i64::from(model.stored.player.get()),
                    capability.clone(),
                    *end,
                )
            })
        })
        .collect();
    roles == found.roles && grants == found.grants && workload.audit_rows == found.audit_rows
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

/// Reopens the world as a restarted server does, then reads it: integrity, orphan rows, the
/// chunk and player counts and the identity rows on a connection of its own while the world is
/// open (so the writer connection did the WAL recovery and that connection is not the last to
/// close), then every chunk and every identity's player through the real loaders.
fn read(seed: u64, path: &Path) -> Found {
    let WorldDb {
        mut client,
        loads,
        player_loads,
        writer,
        ..
    } = WorldDb::open(path, DbSettings::default())
        .unwrap_or_else(|e| panic!("seed {seed}: the world does not open: {e}"));
    let clock = client
        .world_clock_blocking()
        .unwrap_or_else(|e| panic!("seed {seed}: the clock does not load: {e}"));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let (integrity, orphans, saved, surface_rows, rows) = runtime.block_on(async {
        use sqlx::{ConnectOptions, Connection};
        let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(path)
            .connect()
            .await
            .unwrap();
        let integrity: String = sqlx::query_scalar("PRAGMA integrity_check")
            .fetch_one(&mut connection)
            .await
            .unwrap();
        let orphans: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM chunk_edits WHERE chunk NOT IN (SELECT key FROM chunk)",
        )
        .fetch_one(&mut connection)
        .await
        .unwrap();
        let saved: i64 = sqlx::query_scalar("SELECT count(*) FROM chunk")
            .fetch_one(&mut connection)
            .await
            .unwrap();
        let surface_rows: i64 = sqlx::query_scalar("SELECT count(*) FROM column_surface")
            .fetch_one(&mut connection)
            .await
            .unwrap();
        let rows = read_player_rows(&mut connection).await;
        connection.close().await.unwrap();
        (integrity, orphans, saved, surface_rows, rows)
    });
    assert_eq!(integrity, "ok", "seed {seed}");
    assert_eq!(orphans, 0, "seed {seed}: journal rows without a checkpoint");
    assert_eq!(rows.foreign_keys, 0, "seed {seed}: foreign key violations");
    assert_eq!(
        rows.orphans,
        (0, 0, 0),
        "seed {seed}: states without their player, players without their state, identities \
         without their state"
    );
    let mut chunks = Vec::new();
    let mut timed = Vec::new();
    for x in 0..CHUNKS {
        let chunk = loads
            .load_blocking(key(x))
            .unwrap_or_else(|e| panic!("seed {seed}: chunk {x} does not load: {e}"));
        timed.push(chunk.as_ref().map(|chunk| chunk.timed.clone()));
        chunks.push(chunk.map(|chunk| {
            let mut storage = chunk.blob.decode().unwrap();
            let layer = |blob: &Option<ChunkBlob>| {
                blob.as_ref()
                    .map_or(ChunkStorage::Uniform(BlockId::AIR), |blob| {
                        blob.decode().unwrap()
                    })
            };
            let (mut parts, mut fluids) = (layer(&chunk.parts), layer(&chunk.fluids));
            let mut revision = chunk.revision;
            for edit in &chunk.edits {
                storage.set(edit.local, edit.block);
                parts.set(edit.local, edit.second);
                fluids.set(edit.local, edit.fluid);
                revision = edit.revision;
            }
            ([storage, parts, fluids], revision)
        }));
    }
    // Each chunk's column through the real sky load: its own row only (one chunk a column).
    let mut sky = Vec::new();
    for x in 0..CHUNKS {
        let rows = loads
            .load_sky_blocking(key(x))
            .unwrap_or_else(|e| panic!("seed {seed}: the sky of chunk {x} does not load: {e}"));
        assert!(rows.len() <= 1, "seed {seed}: sky rows of another chunk");
        sky.push(rows.first().map(|&(chunk, row)| {
            assert_eq!(chunk, key(x), "seed {seed}");
            row
        }));
    }
    // The columns' rows through the real surface load: the workload's chunks are columns
    // (x, 0), x in 0..CHUNKS, one rectangle.
    let mut surface = vec![None; CHUNKS as usize];
    let stored = loads
        .load_surface_blocking((0, 0), (CHUNKS - 1, 0))
        .unwrap_or_else(|e| panic!("seed {seed}: the surface rows do not load: {e}"));
    for (column, entries) in stored {
        assert_eq!(column.z(), 0, "seed {seed}");
        surface[column.x() as usize] = Some(entries);
    }
    let mut players = Vec::new();
    for (provider, subject, player) in rows.identities {
        assert_eq!(
            provider,
            IdentityProvider::DevClient.as_db(),
            "seed {seed}: the identity of player {player}"
        );
        let subject: [u8; 8] = subject.try_into().unwrap_or_else(|subject: Vec<u8>| {
            panic!(
                "seed {seed}: a dev_client subject of {} bytes",
                subject.len()
            )
        });
        let identity = IdentityKey::dev_client(u64::from_be_bytes(subject));
        let stored = match player_loads.load_blocking(identity.clone()) {
            Ok(PlayerLookup::Found(stored)) => stored,
            other => panic!("seed {seed}: the identity of player {player} loads {other:?}"),
        };
        assert_eq!(
            i64::from(stored.player.get()),
            player,
            "seed {seed}: an identity loads another player than its row names"
        );
        players.push((identity, stored));
    }
    drop(loads);
    drop(player_loads);
    writer.shutdown().unwrap();
    Found {
        chunks,
        saved,
        players,
        player_rows: rows.players,
        roles: rows.roles,
        grants: rows.grants,
        audit_rows: rows.audit_rows,
        sky,
        surface,
        surface_rows,
        timed,
        clock,
    }
}

/// What a check reads of the player tables in SQL.
struct PlayerRows {
    /// Rows of `PRAGMA foreign_key_check`.
    foreign_keys: usize,
    /// States without their `player`, `player` rows without their state, identities without
    /// their state.
    orphans: (i64, i64, i64),
    /// Rows of the `player` table.
    players: i64,
    /// Every `player_identity` row (provider, subject, player), in player id order.
    identities: Vec<(String, Vec<u8>, i64)>,
    /// The permission tables (step D5-5b), in key order, and the audit rows.
    roles: Vec<(i64, String)>,
    grants: Vec<(i64, String, Option<i64>)>,
    audit_rows: i64,
}

/// The player tables' rows a check counts or compares, read in SQL on `connection`.
async fn read_player_rows(connection: &mut sqlx::sqlite::SqliteConnection) -> PlayerRows {
    let foreign_keys = sqlx::query("PRAGMA foreign_key_check")
        .fetch_all(&mut *connection)
        .await
        .unwrap()
        .len();
    let orphans = sqlx::query_as(
        "SELECT \
         (SELECT count(*) FROM player_state WHERE player NOT IN (SELECT id FROM player)), \
         (SELECT count(*) FROM player WHERE id NOT IN (SELECT player FROM player_state)), \
         (SELECT count(*) FROM player_identity \
          WHERE player NOT IN (SELECT player FROM player_state))",
    )
    .fetch_one(&mut *connection)
    .await
    .unwrap();
    let players = sqlx::query_scalar("SELECT count(*) FROM player")
        .fetch_one(&mut *connection)
        .await
        .unwrap();
    let identities = sqlx::query_as(
        "SELECT provider, subject, player FROM player_identity \
         ORDER BY player, provider, subject",
    )
    .fetch_all(&mut *connection)
    .await
    .unwrap();
    let roles = sqlx::query_as("SELECT player, role FROM player_role ORDER BY player")
        .fetch_all(&mut *connection)
        .await
        .unwrap();
    let grants = sqlx::query_as(
        "SELECT player, capability, expires_ms FROM player_capability \
         ORDER BY player, capability",
    )
    .fetch_all(&mut *connection)
    .await
    .unwrap();
    let audit_rows = sqlx::query_scalar("SELECT count(*) FROM permission_audit")
        .fetch_one(&mut *connection)
        .await
        .unwrap();
    PlayerRows {
        foreign_keys,
        orphans,
        players,
        identities,
        roles,
        grants,
        audit_rows,
    }
}

/// Whether every chunk is saved as in the model and at its revision.
fn same_revisions(
    model: &[ModelChunk],
    found: &[Option<([ChunkStorage; 3], ChunkRevision)>],
) -> bool {
    model.iter().zip(found).all(|(chunk, found)| match found {
        None => !chunk.saved,
        Some((_, revision)) => chunk.saved && *revision == chunk.revision,
    })
}

/// Whether the database holds exactly the model's players: the same ids, identities, sessions
/// and snapshots, and no other `player` row or identity.
fn same_players(model: &[ModelPlayer], found: &Found) -> bool {
    found.player_rows == model.len() as i64
        && found.players.len() == model.len()
        && model
            .iter()
            .zip(&found.players)
            .all(|(model, (identity, stored))| {
                model.identity == *identity && model.stored == *stored
            })
}

/// Whether every block, second part (step M5) and fluid (step W5) of every saved chunk is the model's.
fn same_blocks(model: &[ModelChunk], found: &[Option<([ChunkStorage; 3], ChunkRevision)>]) -> bool {
    model.iter().zip(found).all(|(chunk, found)| match found {
        None => true,
        Some((layers, _)) => (0..CHUNK_CELLS).map(local).all(|cell| {
            let model = [&chunk.storage, &chunk.parts, &chunk.fluids];
            layers.each_ref().map(|layer| layer.get(cell)) == model.map(|layer| layer.get(cell))
        }),
    })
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

/// The first seed from `from` (and its first tick within 150) whose tick creates a player,
/// joins another, saves one, writes journal rows and checkpoints, and changes a player's
/// permissions (step D5-5b: written last, in the same transaction), sky rows (ADR 0042 step
/// L5) and a surface row (ADR 0046 step L3): a kill inside it must
/// show none of them, a kill after its `COMMIT` all of them. Every tick passes every kill
/// point once (no batch is empty), so the tick is the pass.
fn tick_with_every_row(from: u64) -> (u64, u32) {
    for seed in from..from + 100 {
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
            {
                return (seed, tick);
            }
        }
    }
    panic!(
        "no seed in {from}..{} makes a tick with every kind of row",
        from + 100
    );
}

/// 300 more (`cargo nextest run -p game_persistence --run-ignored only kills_at_many`).
#[test]
#[ignore = "long: 300 kills"]
fn kills_at_many_seeded_moments() {
    for seed in 1_000..1_300 {
        kill_and_check(seed);
    }
}
