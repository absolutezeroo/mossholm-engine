//! `world-check` (ADR 0037): what a world needs before it opens with the current content,
//! without opening it. Read-only from start to end: the world's lock is taken (and kept for the
//! scan) only to refuse a world another process holds (a world without a lock file is checked
//! unlocked, said in the report), the database is read through a
//! `game_persistence::WorldProbe` (no migration; nothing created for a world closed cleanly; a
//! crashed one, with a `-wal`, is read through it like any reader, which may create its
//! `-shm`), and every saved chunk is
//! read and replayed as a load does. It reports the missing content with its cells and chunks
//! per block and the consent token the server would ask for, the mixed cells with a missing
//! half (naming the cell and both keys), the mixed cells no rule allows although both their
//! blocks exist (a half-cell type turned into another shape: reported only, ADR 0037's open
//! point), unreadable chunks, a removal interrupted, a land another version of the generator made, and
//! the backups. Beside it, which stacks are larger than the packs let one be ([`check_stacks`]). Run by the `world_check`
//! example (`cargo xtask world-check`).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::{self, OpenOptions, TryLockError};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use game_content::{
    blocks::BlockTableError,
    missing::{ConsentToken, MissingContent},
};
use game_persistence::{
    ChunkKey, DbError, MAX_CHUNK_KEYS_PAGE, MetaKey, RealmId, TMP_SUFFIX, WorldProbe,
    latest_schema_version,
};
use game_voxel::{
    BlockId, BlockPos, BlockRegistry, Cell, ChunkPos, LocalPos,
    chunk::{FluidLayerError, SupportNeeds, check_fluid_layers, scan_supports},
};
use game_worldgen::GENERATOR_VERSION;

use crate::opening::BACKUPS_DIR;
use crate::opening::missing_content::{folder_id, parse_marker, parse_removed};
use crate::opening::new_land::{NewLand, new_land};
use crate::world::acquire::{Replayed, replay};
use crate::world::started::{LostDatabase, refuse_lost_database};
use crate::world::{DATABASE_FILE, LOCK_FILE, validate_world_name};

mod stacks;
#[cfg(test)]
mod tests;

pub use stacks::{ItemOverflow, Overflow, StackCheck, check_stacks};

/// How many mixed cells of each kind a report names (the rest are counted).
const NAMED_CELLS: usize = 50;

/// A mixed cell the report names: where it is and its two stored keys.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MixedCell {
    pub realm: RealmId,
    pub pos: BlockPos,
    pub first: String,
    pub second: String,
}

/// A removal under way, as its marker says.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PendingRemoval {
    pub blocks: usize,
    pub backup: String,
    /// Whether a batch committed already.
    pub started: bool,
}

/// What [`check_world`] found.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct WorldCheck {
    /// The world was never started (no database): nothing to check.
    pub never_started: bool,
    /// The world's clock as it was last saved, in game ticks (ADR 0052).
    pub clock: u64,
    pub missing: MissingContent,
    /// The token the server asks for (`None` when nothing is missing).
    pub token: Option<ConsentToken>,
    /// Per missing id: the cells holding it (either part) and the chunks they are in.
    pub cells: BTreeMap<BlockId, (u64, u64)>,
    /// Mixed cells with a missing half (the first [`NAMED_CELLS`]) and how many in all.
    pub missing_halves: Vec<MixedCell>,
    pub missing_halves_total: u64,
    /// Mixed cells no rule allows though both blocks exist (the first [`NAMED_CELLS`]).
    pub invalid_pairs: Vec<MixedCell>,
    pub invalid_pairs_total: u64,
    /// Blocks whose support, inside their own chunk, is gone: they fall at their chunk's next
    /// load (ADR 0038; a support across a chunk border is judged then too, not counted here).
    pub falls: u64,
    /// Chunks that cannot be read, and why (rows that are no chunk key included).
    pub unreadable: Vec<(String, String)>,
    pub chunks: u64,
    pub pending: Option<PendingRemoval>,
    /// Another version of the generator made its land (ADR 0020, amendment of 2026-12-25).
    pub new_land: Option<NewLand>,
    /// Why this build cannot go on with its land at all: a newer one's, or a record it cannot read.
    pub land_refused: Option<String>,
    /// The world's schema when older than this build's (`(world, build)`): migrated at its
    /// next open, its chunks are not scanned until then (the block table check still runs).
    pub older_schema: Option<(i64, i64)>,
    /// The backup folders, finished or not (a name ending in `.tmp`), sorted.
    pub backups: Vec<String>,
    /// The world had no lock file to take: another game could have opened it during the
    /// check, whose results may then be stale.
    pub unlocked: bool,
}

impl WorldCheck {
    /// Whether the world needs a person before it opens as it was: missing content to remove,
    /// a removal to finish, chunks that cannot be read, or cells no rule allows.
    #[must_use]
    pub fn needs_action(&self) -> bool {
        !self.missing.is_empty()
            || self.pending.is_some()
            || self.new_land.is_some()
            || self.land_refused.is_some()
            || !self.unreadable.is_empty()
            || self.invalid_pairs_total > 0
    }

    /// The report a person reads.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut text = String::new();
        if self.never_started {
            text.push_str("never started: nothing to check\n");
            return text;
        }
        let _ = writeln!(text, "world clock: {} ticks", self.clock);
        match self.older_schema {
            Some((world, build)) => {
                let _ = writeln!(
                    text,
                    "chunks not scanned: the world's database is older than this build (schema \
                     {world}, this build {build}); it is migrated when it next opens"
                );
            }
            None => {
                let _ = writeln!(text, "chunks saved: {}", self.chunks);
            }
        }
        if self.missing.is_empty() {
            text.push_str("missing content: none\n");
        } else {
            let packs: Vec<String> = self
                .missing
                .packs()
                .into_iter()
                .map(|(pack, blocks)| format!("{pack} ({blocks})"))
                .collect();
            let _ = writeln!(text, "missing content, from {}:", packs.join(", "));
            for block in self.missing.blocks() {
                let (cells, chunks) = self.cells.get(&block.id).copied().unwrap_or_default();
                let _ = writeln!(
                    text,
                    "  {} (id {}): {cells} cells in {chunks} chunks",
                    block.key, block.id.0
                );
            }
            if let Some(token) = &self.token {
                let _ = writeln!(
                    text,
                    "  to remove them (they become air, after a backup): start the dedicated \
                     server with --remove-missing-content={token}, or confirm in the single \
                     player's world list"
                );
            }
        }
        if self.falls > 0 {
            let _ = writeln!(
                text,
                "blocks that no longer stand: {} (they fall when their chunk next loads)",
                self.falls
            );
        }
        cell_list(
            &mut text,
            "mixed cells with a missing half",
            &self.missing_halves,
            self.missing_halves_total,
        );
        cell_list(
            &mut text,
            "mixed cells no rule allows",
            &self.invalid_pairs,
            self.invalid_pairs_total,
        );
        if !self.unreadable.is_empty() {
            let _ = writeln!(
                text,
                "unreadable chunks ({}; quarantined when loaded, but around the spawn point the \
                 world does not open until they are generated again, which its start offers):",
                self.unreadable.len()
            );
            for (chunk, why) in &self.unreadable {
                let _ = writeln!(text, "  {chunk}: {why}");
            }
        }
        if let Some(pending) = &self.pending {
            let _ = writeln!(
                text,
                "a removal of {} blocks is under way ({}): it resumes at the next start, backup {}",
                pending.blocks,
                if pending.started {
                    "some chunks done"
                } else {
                    "no chunk done yet"
                },
                pending.backup
            );
        }
        if let Some(reason) = &self.land_refused {
            let _ = writeln!(text, "{reason}");
        }
        if let Some(NewLand { from, token }) = &self.new_land {
            let _ = writeln!(
                text,
                "its land was made by version {from} of the world generator, this build has version \
                 {GENERATOR_VERSION}: what was explored is kept, the rest will be the new version's; to \
                 agree, after a backup: start the dedicated server with --accept-new-land={token}, or \
                 confirm in the single player's world list"
            );
        }
        if self.backups.is_empty() {
            text.push_str("backups: none\n");
        } else {
            let _ = writeln!(
                text,
                "backups ({BACKUPS_DIR}/): {}",
                self.backups.join(", ")
            );
        }
        if self.unlocked {
            text.push_str(
                "the world has no lock file (copied or restored by hand): checked unlocked, \
                 results may be stale if a game opened it meanwhile\n",
            );
        }
        let _ = writeln!(
            text,
            "{}",
            if self.needs_action() {
                "action needed"
            } else {
                "nothing to do"
            }
        );
        text
    }
}

fn cell_list(text: &mut String, title: &str, cells: &[MixedCell], total: u64) {
    if total == 0 {
        return;
    }
    let _ = writeln!(text, "{title}: {total}");
    for cell in cells {
        let _ = writeln!(
            text,
            "  ({}, {}, {}){}: {} + {}",
            cell.pos.x,
            cell.pos.y,
            cell.pos.z,
            in_realm(cell.realm),
            cell.first,
            cell.second
        );
    }
    if total > cells.len() as u64 {
        let _ = writeln!(text, "  and {} more", total - cells.len() as u64);
    }
}

/// Why a world could not be checked.
#[derive(Debug, thiserror::Error)]
pub enum WorldCheckError {
    #[error("{}: another process holds this world: close it first", .0.display())]
    Locked(PathBuf),
    #[error("{}: {source}", .path.display())]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error(transparent)]
    Lost(#[from] LostDatabase),
    #[error("{}: {source}", .path.display())]
    Database { path: PathBuf, source: DbError },
    #[error(
        "{}: written by a newer build of the game (schema {world}, this build {build})",
        .path.display()
    )]
    NewerSchema {
        path: PathBuf,
        world: i64,
        build: i64,
    },
    #[error("{}: {source}", .path.display())]
    Table {
        path: PathBuf,
        source: BlockTableError,
    },
    #[error("{}: the world's {key} record: {detail}", .path.display())]
    Record {
        path: PathBuf,
        key: &'static str,
        detail: String,
    },
}

/// Checks the world in folder `dir` against `content` (module doc). Never writes.
pub fn check_world(dir: &Path, content: &BlockRegistry) -> Result<WorldCheck, WorldCheckError> {
    // Held until the scan ends, so no game opens the world meanwhile.
    let lock = hold_lock(dir)?;
    let path = dir.join(DATABASE_FILE);
    let db_error = |source| WorldCheckError::Database {
        path: path.clone(),
        source,
    };
    let mut check = WorldCheck {
        backups: backups(&dir.join(BACKUPS_DIR))?,
        unlocked: lock.is_none(),
        ..WorldCheck::default()
    };
    let Some(mut probe) = WorldProbe::open(&path).map_err(db_error)? else {
        refuse_lost_database(dir)?;
        check.never_started = true;
        return Ok(check);
    };
    let (world_schema, build_schema) = (
        probe.schema_version().map_err(db_error)?,
        latest_schema_version(),
    );
    if world_schema > build_schema {
        return Err(WorldCheckError::NewerSchema {
            path,
            world: world_schema,
            build: build_schema,
        });
    }
    // One that cannot be read keeps the world from opening: said here first.
    check.clock = probe.world_clock().map_err(db_error)?;
    let record = |key: MetaKey, detail: String| WorldCheckError::Record {
        path: path.clone(),
        key: key.as_str(),
        detail,
    };
    // Under its real name, as the server's token is bound to it; what refuses its land is said with
    // the rest, not instead of it.
    match new_land(&fs::canonicalize(dir).unwrap_or_else(|_| dir.to_owned())) {
        Ok(land) => check.new_land = land,
        Err(error) => check.land_refused = Some(error.to_string()),
    }
    if let Some(text) = probe.meta(MetaKey::ContentRemoval).map_err(db_error)? {
        let marker =
            parse_marker(&text).map_err(|e| record(MetaKey::ContentRemoval, e.to_string()))?;
        check.pending = Some(PendingRemoval {
            blocks: marker.blocks.len(),
            backup: marker.backup.clone(),
            started: marker.cursor.is_some(),
        });
    }
    let removed = match probe.meta(MetaKey::RemovedBlocks).map_err(db_error)? {
        Some(text) => {
            parse_removed(&text).map_err(|e| record(MetaKey::RemovedBlocks, e.to_string()))?
        }
        None => Default::default(),
    };
    let table = probe.block_names().map_err(db_error)?;
    let blocks = game_content::blocks::assign_block_ids(content, &table).map_err(|source| {
        WorldCheckError::Table {
            path: path.clone(),
            source,
        }
    })?;
    let detection = MissingContent::detect(&blocks, &removed.ids());
    check.missing = detection.missing;
    // The token the server would compute: the world's folder id as the server names it (the
    // path as typed may differ in case, or end in `..`): no token when it is no world name.
    let id = fs::canonicalize(dir)
        .ok()
        .map(|real| folder_id(&real))
        .filter(|id| validate_world_name(id).is_ok());
    if !check.missing.is_empty()
        && let Some(id) = id
    {
        check.token = Some(check.missing.token(&id, removed.removals));
    }
    if world_schema < build_schema {
        check.older_schema = Some((world_schema, build_schema));
        probe.close().map_err(db_error)?;
        return Ok(check);
    }
    let registry = &blocks.registry;
    let needs = SupportNeeds::of(registry);
    let mut after = None;
    loop {
        let page = probe
            .chunk_keys(after, MAX_CHUNK_KEYS_PAGE)
            .map_err(db_error)?;
        for raw in &page.invalid {
            check
                .unreadable
                .push((format!("row {raw}"), "no chunk of the world".to_owned()));
        }
        for key in page.keys {
            check.chunks += 1;
            let name = chunk_name(key);
            let stored = match probe.chunk(key) {
                Ok(Some(stored)) => stored,
                Ok(None) => continue,
                Err(DbError::Corrupt { detail, .. }) => {
                    check.unreadable.push((name, detail));
                    continue;
                }
                Err(e) => return Err(db_error(e)),
            };
            match replay(&stored) {
                Ok(replayed) => {
                    let owed = scan_supports(
                        &replayed.cells.blocks,
                        replayed.cells.parts.as_ref(),
                        &needs,
                        registry,
                        true,
                    );
                    check.falls += owed.unsupported.len() as u64;
                    scan(&mut check, registry, key, &replayed);
                    if let Some(broken) = broken_fluids(&check.missing, registry, &replayed) {
                        check.unreadable.push((name, broken.to_string()));
                    }
                }
                Err(e) => check.unreadable.push((name, e.to_string())),
            }
        }
        match page.last {
            Some(last) if page.rows >= MAX_CHUNK_KEYS_PAGE as usize => after = Some(last),
            _ => break,
        }
    }
    probe.close().map_err(db_error)?;
    drop(lock);
    Ok(check)
}

/// Why the fluid layer makes the chunk unreadable (ADR 0047), as its load would find: a type
/// that became a fluid or stopped being one. A fluid its cell no longer holds is moved out by
/// the load, and a lost pack's fluid by its removal.
fn broken_fluids(
    missing: &game_content::missing::MissingContent,
    registry: &BlockRegistry,
    replayed: &Replayed,
) -> Option<FluidLayerError> {
    let cells = &replayed.cells;
    let fluids = cells.fluids.as_ref();
    if fluids.is_some_and(|fluids| fluids.may_hold(|id| missing.contains(id))) {
        return None;
    }
    check_fluid_layers(registry, &cells.blocks, cells.parts.as_ref(), fluids)
        .err()
        .filter(|error| *error != FluidLayerError::NotHeld)
}

/// Counts one chunk's cells into `check`.
fn scan(check: &mut WorldCheck, registry: &BlockRegistry, chunk: ChunkKey, replayed: &Replayed) {
    let cells = &replayed.cells;
    let missing = &check.missing;
    let holds_missing = cells.blocks.may_hold(|id| missing.contains(id))
        || cells
            .parts
            .as_ref()
            .is_some_and(|parts| parts.may_hold(|id| missing.contains(id)));
    let mut per_id: BTreeMap<BlockId, u64> = BTreeMap::new();
    // The fluids of a lost pack (ADR 0047), counted as its blocks are.
    if let Some(fluids) = &cells.fluids
        && fluids.may_hold(|id| missing.contains(id))
    {
        for fluid in LocalPos::all().map(|local| fluids.get(local)) {
            if missing.contains(fluid) {
                *per_id.entry(fluid).or_default() += 1;
            }
        }
    }
    let scanned = (holds_missing || cells.parts.is_some()).then(LocalPos::all);
    for local in scanned.into_iter().flatten() {
        let cell = Cell {
            first: cells.blocks.get(local),
            second: cells
                .parts
                .as_ref()
                .map_or(BlockId::AIR, |parts| parts.get(local)),
        };
        let mut gone = false;
        for part in cell.parts() {
            if check.missing.contains(part) {
                *per_id.entry(part).or_default() += 1;
                gone = true;
            }
        }
        if !cell.is_mixed() {
            continue;
        }
        let named = MixedCell {
            realm: chunk.realm(),
            pos: chunk.pos().block(local),
            first: key_of(registry, cell.first),
            second: key_of(registry, cell.second),
        };
        if gone {
            check.missing_halves_total += 1;
            if check.missing_halves.len() < NAMED_CELLS {
                check.missing_halves.push(named);
            }
        } else if !registry.is_normal_cell(cell) {
            check.invalid_pairs_total += 1;
            if check.invalid_pairs.len() < NAMED_CELLS {
                check.invalid_pairs.push(named);
            }
        }
    }
    for (id, count) in per_id {
        let entry = check.cells.entry(id).or_default();
        entry.0 += count;
        entry.1 += 1;
    }
}

fn key_of(registry: &BlockRegistry, id: BlockId) -> String {
    registry
        .name(id)
        .map_or_else(|| format!("id {}", id.0), str::to_owned)
}

fn chunk_name(key: ChunkKey) -> String {
    let ChunkPos { x, y, z } = key.pos();
    format!("chunk ({x}, {y}, {z}){}", in_realm(key.realm()))
}

/// What follows a place, for a person to find it: nothing in the main realm.
fn in_realm(realm: RealmId) -> String {
    if realm.is_main() {
        String::new()
    } else {
        format!(" of realm {}", realm.get())
    }
}

/// The world's lock, taken read-only and kept (never created: a world without one was never
/// opened). `None` when there is no lock file.
fn hold_lock(dir: &Path) -> Result<Option<fs::File>, WorldCheckError> {
    let path = dir.join(LOCK_FILE);
    let io = |source| WorldCheckError::Io {
        path: path.clone(),
        source,
    };
    let file = match OpenOptions::new().read(true).open(&path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(io(e)),
    };
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Err(WorldCheckError::Locked(dir.to_owned())),
        Err(TryLockError::Error(e)) => Err(io(e)),
    }
}

/// The names in the backups folder (none when it does not exist), sorted.
fn backups(folder: &Path) -> Result<Vec<String>, WorldCheckError> {
    let io = |source| WorldCheckError::Io {
        path: folder.to_owned(),
        source,
    };
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(io(e)),
    };
    let mut names = Vec::new();
    for entry in entries {
        let name = entry
            .map_err(io)?
            .file_name()
            .to_string_lossy()
            .into_owned();
        names.push(match name.strip_suffix(TMP_SUFFIX) {
            Some(base) => format!("{base}{TMP_SUFFIX} (unfinished)"),
            None => name,
        });
    }
    names.sort();
    Ok(names)
}
