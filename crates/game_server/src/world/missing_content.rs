//! A world's missing content (ADR 0037): blocks of its table no loaded pack defines, removed
//! only with a person's consent, after a verified backup. Both binaries open a world through
//! [`open_world_store`]: between `open_world` (the lock, `world.ron`) and the world database's
//! first write, [`check_missing_content`] looks at the closed database read-only
//! (`game_persistence::WorldProbe`), and, when blocks are missing, requires the consent token
//! of exactly that set ([`game_content::MissingContent::token`]) before it backs the world up;
//! once the database is open, [`apply_removal`] turns every missing block into air, a batch at
//! a time, each batch one transaction carrying the removal marker (`world_meta`
//! `content_removal`), so a crash resumes at the next open without asking again and without a
//! new backup. The last batch deletes the marker and records the ids in `removed_blocks`.
//!
//! Every chunk is replayed (checkpoint and journal) and, when it holds a missing block,
//! written back as a checkpoint at its next revision (which deletes its journal), never patched
//! in place: a journal row whose first part was the missing block would replay into a cell no
//! rule allows. Chunks without a missing block are never written; an unreadable one is skipped
//! and counted (the world still quarantines it, as before). Start-up only: blocking calls
//! before the app runs (INV-09), a person's decision rather than a sweep (INV-30).

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use bevy::log::{debug, info, warn};
use game_content::{BlockTableError, ConsentToken, MissingBlock, MissingContent};
use game_persistence::{
    BackupCounts, BackupError, ChunkKey, ChunkLoads, DbError, MAX_CHUNK_KEYS_PAGE, MetaChange,
    MetaKey, Outcome, Request, Rewrite, SkyRow, SkyWrite, TMP_SUFFIX, WorldProbe,
    latest_schema_version, remove_stale_backups, set_meta_before_open,
};
use game_voxel::{
    BlockFlags, BlockId, BlockRegistry, CHUNK_FORMAT_VERSION, ChunkRevision, ColumnMask,
    blocker_columns, remove_blocks, remove_fluids,
};
use serde::{Deserialize, Serialize};

use super::acquire::{Replayed, replay};
use super::database::{LoadedWorld, OpenedStore, WorldDatabaseError, open_world_database};
use super::folder::{OpenedWorld, WORLD_FILE};
use super::save::checkpoint_from;
use super::started::refuse_lost_database;
use super::{DATABASE_FILE, chunk_data_at, utc_now};
use crate::ServerConfig;

#[cfg(test)]
pub(crate) mod tests;

/// The folder of a world's backups, inside the world's folder (it travels with the world and
/// sits on its volume, so a backup's final rename is atomic).
pub const BACKUPS_DIR: &str = "backups";

/// What a backup's folder holds beside its database and its `world.ron`: [`manifest`].
pub(super) const BACKUP_MANIFEST: &str = "backup.ron";

/// The end of a removal backup's folder name, after its UTC stamp.
const BACKUP_KIND: &str = "missing-content";

/// The format of the removal marker this build writes and reads.
const MARKER_FORMAT: u32 = 1;

/// The format of `removed_blocks` this build writes and reads.
const REMOVED_FORMAT: u32 = 1;

/// What a rewritten chunk costs a batch besides its bytes: the page its row touches at least
/// (the world file's page size), so a batch of nearly empty chunks stays bounded too.
const ROW_COST: usize = 4_096;

/// How many missing blocks a message names before "and N more".
const NAMED_BLOCKS: usize = 8;

/// A removal under way, as `world_meta`'s `content_removal` holds it (JSON).
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Marker {
    format: u32,
    /// The frozen set: each missing id with its stored key.
    pub(super) blocks: Vec<(u16, String)>,
    /// The backup's folder name in [`BACKUPS_DIR`].
    pub(super) backup: String,
    /// The last chunk key of the last committed batch; `None` before the first.
    pub(super) cursor: Option<i64>,
    /// Chunks skipped so far (unreadable).
    skipped: u64,
}

/// What `world_meta`'s `removed_blocks` holds (JSON): how many removals the world accepted
/// (part of every consent token, so a token never consents twice) and the ids they removed
/// that are still placeholders.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Removed {
    format: u32,
    pub(super) removals: u64,
    ids: BTreeSet<u16>,
}

impl Removed {
    pub(super) fn ids(&self) -> BTreeSet<BlockId> {
        self.ids.iter().copied().map(BlockId).collect()
    }
}

/// What a world list shows of a world's content (ADR 0037): read-only, as
/// [`check_missing_content`] would decide at its open, without the backup.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ContentStatus {
    /// Every block of its table is defined (or was removed with consent), or it was never
    /// started.
    Complete,
    /// Blocks no loaded pack defines: playing it needs this token's consent.
    Missing {
        missing: MissingContent,
        token: ConsentToken,
    },
    /// A removal was interrupted: it resumes when the world is played, without asking.
    RemovalInterrupted,
}

/// The [`ContentStatus`] of the world in folder `dir` with `content`. Never writes; the caller
/// lists a world another process holds as such without calling this (its database may be
/// mid-write, which the probe reads consistently anyway).
pub fn content_status(
    dir: &Path,
    content: &BlockRegistry,
) -> Result<ContentStatus, MissingContentError> {
    let path = dir.join(DATABASE_FILE);
    let probe_error = |source| MissingContentError::Probe {
        path: path.clone(),
        source,
    };
    let Some(mut probe) = WorldProbe::open(&path).map_err(probe_error)? else {
        refuse_lost_database(dir).map_err(WorldDatabaseError::from)?;
        return Ok(ContentStatus::Complete);
    };
    if let Some(text) = probe.meta(MetaKey::ContentRemoval).map_err(probe_error)? {
        parse_marker(&text).map_err(|e| e.at(&path, MetaKey::ContentRemoval))?;
        return Ok(ContentStatus::RemovalInterrupted);
    }
    let removed = read_removed(&mut probe, &path)?;
    let table = probe.block_names().map_err(probe_error)?;
    probe.close().map_err(probe_error)?;
    let blocks = game_content::assign_block_ids(content, &table).map_err(|source| {
        MissingContentError::Table {
            path: path.clone(),
            source,
        }
    })?;
    let missing = MissingContent::detect(&blocks, &removed.ids()).missing;
    if missing.is_empty() {
        return Ok(ContentStatus::Complete);
    }
    let token = missing.token(&folder_id(dir), removed.removals);
    Ok(ContentStatus::Missing { missing, token })
}

/// What a world needs about its missing content, decided before its database is opened.
#[derive(Debug)]
pub struct RemovalPlan(Plan);

#[derive(Debug)]
enum Plan {
    /// Nothing missing, nothing to record.
    Nothing,
    /// Nothing missing, but `removed_blocks` named ids whose pack is back: written back
    /// without them.
    Prune(Removed),
    /// Remove the marker's blocks: a fresh removal (backup just made) or one resumed.
    Remove { marker: Marker, resumed: bool },
}

impl RemovalPlan {
    /// Whether opening the world will remove blocks.
    #[must_use]
    pub fn removes(&self) -> bool {
        matches!(self.0, Plan::Remove { .. })
    }
}

/// What a removal did.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct RemovalReport {
    pub chunks_rewritten: u64,
    pub cells_removed: u64,
    pub chunks_skipped: u64,
}

/// Why a world with missing content did not open. Nothing is written to it in any of these
/// cases but [`MissingContentError::Removal`], where the removal resumes at the next open, and
/// a [`MissingContentError::NeedsConsent`] after a resumed removal (the world was opened to
/// finish it: its new block rows and content hash are written, as at any open).
#[derive(Debug, thiserror::Error)]
pub enum MissingContentError {
    #[error("{}: {source}", .path.display())]
    Probe { path: PathBuf, source: DbError },
    #[error(
        "{}: {source}\nThe world's block table is damaged: restore a backup of the world",
        .path.display()
    )]
    Table {
        path: PathBuf,
        source: BlockTableError,
    },
    #[error(
        "{}: the world's {key} record is damaged ({detail}); restore a backup of the world",
        .path.display()
    )]
    Damaged {
        path: PathBuf,
        key: &'static str,
        detail: String,
    },
    #[error(
        "{}: the world's {key} record was written by a newer build of the game: open the \
         world with that build",
        .path.display()
    )]
    Newer { path: PathBuf, key: &'static str },
    #[error(
        "{}: written by a newer build of the game (schema {world}, this build {build}): open \
         the world with that build",
        .path.display()
    )]
    NewerSchema {
        path: PathBuf,
        world: i64,
        build: i64,
    },
    #[error(
        "a removal token was given, but nothing is missing from world {world:?}: remove the \
         --remove-missing-content option (left in place, it would consent again the day the \
         same blocks go missing)"
    )]
    NothingMissing { world: String },
    #[error("{}", needs_consent(world, missing, token))]
    NeedsConsent {
        world: String,
        missing: MissingContent,
        token: ConsentToken,
    },
    #[error(
        "{}\nThe token given ({given}) is not this one: it was printed for another set of \
         blocks, another world, or before an earlier removal.",
        needs_consent(world, missing, token)
    )]
    WrongToken {
        world: String,
        missing: MissingContent,
        token: ConsentToken,
        given: ConsentToken,
    },
    #[error("backing up the world before removing its missing content: {0}")]
    Backup(#[from] BackupError),
    #[error(transparent)]
    Database(#[from] WorldDatabaseError),
    #[error(
        "{}: removing the missing content stopped ({detail}); it resumes at the next start",
        .path.display()
    )]
    Removal { path: PathBuf, detail: String },
}

impl MissingContentError {
    /// The missing content and the token that consents to removing it, when consent is what
    /// the world needs.
    #[must_use]
    pub fn needs_consent_for(&self) -> Option<(&MissingContent, &ConsentToken)> {
        match self {
            Self::NeedsConsent { missing, token, .. } | Self::WrongToken { missing, token, .. } => {
                Some((missing, token))
            }
            _ => None,
        }
    }
}

/// Opens a world's database as [`open_world_database`] does, with its missing content checked
/// first and removed after (module doc): the one way both binaries open a world. `consent` is
/// the token a person gave (the dedicated server's `--remove-missing-content`, the single
/// player's panel); without the right one, a world with missing content does not open and
/// nothing is written to it.
pub fn open_world_store(
    config: &ServerConfig,
    opened: OpenedWorld,
    content: &BlockRegistry,
    consent: Option<&ConsentToken>,
) -> Result<OpenedStore, MissingContentError> {
    let plan = check_missing_content(&opened, content, consent)?;
    let resumed = matches!(plan.0, Plan::Remove { resumed: true, .. });
    let mut store = open_world_database(config, opened, content)?;
    apply_removal(plan, &mut store.world, config.removal_batch_bytes())?;
    if resumed {
        // A pack lost between the crash and this start is missing content of its own: never
        // opened as placeholders without asking.
        still_missing(&mut store.world)?;
    }
    Ok(store)
}

/// What the world at `opened` needs before its database is opened (module doc): nothing
/// (also a world never started), a resumed removal, or, with the consent of exactly its
/// missing content, a fresh one whose backup is made here. Writes nothing to the world.
pub fn check_missing_content(
    opened: &OpenedWorld,
    content: &BlockRegistry,
    consent: Option<&ConsentToken>,
) -> Result<RemovalPlan, MissingContentError> {
    let path = opened.dir.join(DATABASE_FILE);
    let probe_error = |source| MissingContentError::Probe {
        path: path.clone(),
        source,
    };
    let Some(mut probe) = WorldProbe::open(&path).map_err(probe_error)? else {
        refuse_lost_database(&opened.dir).map_err(WorldDatabaseError::from)?;
        refuse_unused_consent(consent, &opened.meta.name)?;
        return Ok(RemovalPlan(Plan::Nothing));
    };
    // A world this build cannot open is refused before anything is copied (a backup made for
    // an open that then fails would be made again at every try).
    let (world_schema, build_schema) = (
        probe.schema_version().map_err(probe_error)?,
        latest_schema_version(),
    );
    if world_schema > build_schema {
        return Err(MissingContentError::NewerSchema {
            path,
            world: world_schema,
            build: build_schema,
        });
    }
    // Nor is one whose clock cannot be read (ADR 0052).
    probe.world_clock().map_err(probe_error)?;
    let backups = opened.dir.join(BACKUPS_DIR);
    let marker = match probe.meta(MetaKey::ContentRemoval).map_err(probe_error)? {
        Some(text) => Some(parse_marker(&text).map_err(|e| e.at(&path, MetaKey::ContentRemoval))?),
        None => None,
    };
    let keep: Vec<&str> = marker.iter().map(|m| m.backup.as_str()).collect();
    for stale in remove_stale_backups(&backups, &keep)? {
        info!(folder = %stale.display(), "removed an unfinished backup (a crash during it)");
    }
    if let Some(marker) = marker {
        if !backups.join(&marker.backup).join(DATABASE_FILE).is_file() {
            warn!(
                backup = %marker.backup,
                folder = %backups.display(),
                "THE BACKUP OF THIS REMOVAL IS MISSING (a power cut, or deleted by hand): the \
                 removal the player accepted resumes without it; a folder ending in .tmp of \
                 that name, if any, holds what was written of it"
            );
        }
        info!(
            blocks = marker.blocks.len(),
            backup = %marker.backup,
            "a removal of missing content was interrupted: it resumes without asking again"
        );
        if consent.is_some() {
            warn!(
                "a removal token was given while an interrupted removal resumes: the token \
                 does not apply to it (blocks missing after it are asked for again)"
            );
        }
        let defined: Vec<&str> = marker
            .blocks
            .iter()
            .filter(|(_, key)| content.id_of(key).is_some())
            .map(|(_, key)| key.as_str())
            .collect();
        if !defined.is_empty() {
            warn!(
                blocks = ?defined,
                "blocks of the interrupted removal are defined again: the person accepted their \
                 removal, which goes on; the backup holds them"
            );
        }
        return Ok(RemovalPlan(Plan::Remove {
            marker,
            resumed: true,
        }));
    }
    let removed = read_removed(&mut probe, &path)?;
    let table = probe.block_names().map_err(probe_error)?;
    let blocks = game_content::assign_block_ids(content, &table).map_err(|source| {
        MissingContentError::Table {
            path: path.clone(),
            source,
        }
    })?;
    let detection = MissingContent::detect(&blocks, &removed.ids());
    if detection.missing.is_empty() {
        probe.close().map_err(probe_error)?;
        refuse_unused_consent(consent, &opened.meta.name)?;
        if !detection.restored.is_empty() {
            info!(
                ids = ?detection.restored,
                "blocks removed earlier are defined again: their ids are no longer removed"
            );
        }
        return Ok(RemovalPlan(if detection.removed == removed.ids() {
            Plan::Nothing
        } else {
            Plan::Prune(Removed {
                ids: detection.removed.iter().map(|id| id.0).collect(),
                ..removed
            })
        }));
    }
    let world = opened.meta.name.clone();
    let missing = detection.missing;
    let token = missing.token(&folder_id(&opened.dir), removed.removals);
    match consent {
        None => {
            return Err(MissingContentError::NeedsConsent {
                world,
                missing,
                token,
            });
        }
        Some(given) if *given != token => {
            return Err(MissingContentError::WrongToken {
                world,
                missing,
                token,
                given: given.clone(),
            });
        }
        Some(_) => {}
    }
    let world_ron = fs::read(opened.dir.join(WORLD_FILE)).map_err(|source| BackupError::Io {
        path: opened.dir.join(WORLD_FILE),
        source,
    })?;
    let name = free_name(&backups, &format!("{}-{BACKUP_KIND}", stamp(&utc_now())));
    let backup = probe.back_up(&backups, &name, |counts| {
        vec![
            (WORLD_FILE.to_owned(), world_ron),
            (
                BACKUP_MANIFEST.to_owned(),
                manifest(
                    "missing content removed",
                    ("removed", missing.blocks().iter().map(removed_row)),
                    counts,
                )
                .into_bytes(),
            ),
        ]
    })?;
    probe.close().map_err(probe_error)?;
    info!(
        folder = %backup.folder.display(),
        blocks = missing.blocks().len(),
        "world backed up before its missing content is removed"
    );
    let marker = Marker {
        format: MARKER_FORMAT,
        blocks: missing
            .blocks()
            .iter()
            .map(|block| (block.id.0, block.key.clone()))
            .collect(),
        backup: name,
        cursor: None,
        skipped: 0,
    };
    // At once, before anything else is written (migrations, block rows): whatever fails after
    // this resumes the removal at the next open, never asks again nor backs up again.
    set_meta_before_open(&path, MetaKey::ContentRemoval, &marker_text(&marker)).map_err(|e| {
        MissingContentError::Removal {
            path: path.clone(),
            detail: format!("writing the removal marker: {e}"),
        }
    })?;
    Ok(RemovalPlan(Plan::Remove {
        marker,
        resumed: false,
    }))
}

/// Carries `plan` out on the opened world (module doc): blocking calls, before the app runs.
pub fn apply_removal(
    plan: RemovalPlan,
    world: &mut LoadedWorld,
    batch_bytes: usize,
) -> Result<RemovalReport, MissingContentError> {
    let path = world.dir.join(DATABASE_FILE);
    let failed = |detail: String| MissingContentError::Removal {
        path: path.clone(),
        detail,
    };
    match plan.0 {
        Plan::Nothing => Ok(RemovalReport::default()),
        Plan::Prune(removed) => {
            world
                .database
                .0
                .set_meta_blocking(MetaKey::RemovedBlocks, removed_text(&removed))
                .map_err(|e| failed(e.to_string()))?;
            Ok(RemovalReport::default())
        }
        Plan::Remove { marker, .. } => {
            let report = remove(marker, world, batch_bytes).map_err(failed)?;
            info!(
                chunks = report.chunks_rewritten,
                cells = report.cells_removed,
                skipped = report.chunks_skipped,
                "missing content removed"
            );
            if report.chunks_skipped > 0 {
                warn!(
                    chunks = report.chunks_skipped,
                    "unreadable chunks were left as they are (they stay quarantined)"
                );
            }
            Ok(report)
        }
    }
}

/// The removal itself: every saved chunk walked in key order from the marker's cursor.
fn remove(
    mut marker: Marker,
    world: &mut LoadedWorld,
    batch_bytes: usize,
) -> Result<RemovalReport, String> {
    let registry = &world.registry;
    let client = &mut world.database.0;
    let loads = &world.loads.0;
    let ids: BTreeSet<BlockId> = marker.blocks.iter().map(|&(id, _)| BlockId(id)).collect();
    let mut report = RemovalReport {
        chunks_skipped: marker.skipped,
        ..RemovalReport::default()
    };
    let mut after = marker.cursor;
    let mut batch = Vec::new();
    let mut sky = Vec::new();
    let mut bytes = 0usize;
    loop {
        let page = match client.call_blocking(Request::ChunkKeys {
            after,
            limit: MAX_CHUNK_KEYS_PAGE,
        }) {
            Ok(Outcome::ChunkKeys(page)) => page,
            Ok(other) => return Err(format!("unexpected answer {other:?}")),
            Err(e) => return Err(format!("listing chunks: {e}")),
        };
        let last_page = page.rows < MAX_CHUNK_KEYS_PAGE as usize;
        if !page.invalid.is_empty() {
            debug!(rows = ?page.invalid, "chunk rows whose key is no chunk of the world skipped");
            report.chunks_skipped += page.invalid.len() as u64;
        }
        after = page.last.or(after);
        for key in page.keys {
            let stored = match loads.load_blocking(key) {
                Ok(Some(stored)) => stored,
                // Listed a moment ago: gone only if the file changed under us.
                Ok(None) => continue,
                Err(DbError::Corrupt { table, detail }) => {
                    debug!(chunk = ?key.pos(), table, %detail, "unreadable chunk skipped");
                    report.chunks_skipped += 1;
                    continue;
                }
                Err(e) => return Err(format!("reading chunk {:?}: {e}", key.pos())),
            };
            let Replayed { cells, revision } = match replay(&stored) {
                Ok(replayed) => replayed,
                Err(e) => {
                    debug!(chunk = ?key.pos(), error = %e, "unreadable chunk skipped");
                    report.chunks_skipped += 1;
                    continue;
                }
            };
            let removed = |id: BlockId| ids.contains(&id);
            let blocks = remove_blocks(&cells.blocks, cells.parts.as_ref(), removed);
            let fluids = cells
                .fluids
                .as_ref()
                .and_then(|f| remove_fluids(f, removed));
            if blocks.is_none() && fluids.is_none() {
                continue;
            }
            let before = blocker_columns(&cells.blocks, cells.parts.as_ref(), registry);
            let mut cleaned = cells;
            let mut removed_cells = 0_u64;
            if let Some(blocks) = blocks {
                removed_cells += u64::from(blocks.cells);
                (cleaned.blocks, cleaned.parts) = (blocks.blocks, blocks.parts);
            }
            // A lost pack's fluid leaves no fluid (ADR 0047).
            if let Some(fluids) = fluids {
                removed_cells += u64::from(fluids.cells);
                cleaned.fluids = fluids.fluids;
            }
            let after = blocker_columns(&cleaned.blocks, cleaned.parts.as_ref(), registry);
            sky.extend(sky_after(loads, key, before, after)?);
            let next = ChunkRevision(revision.0.wrapping_add(1));
            let message = chunk_data_at(key.pos(), &cleaned, next)
                .map_err(|e| format!("encoding chunk {:?}: {e}", key.pos()))?;
            let checkpoint = checkpoint_from(&message)
                .ok_or_else(|| format!("chunk {:?} makes no checkpoint", key.pos()))?;
            bytes = bytes
                .saturating_add(ROW_COST)
                .saturating_add(checkpoint.blob.bytes().len())
                .saturating_add(checkpoint.parts.as_ref().map_or(0, |p| p.bytes().len()))
                .saturating_add(checkpoint.fluids.as_ref().map_or(0, |f| f.bytes().len()));
            batch.push(checkpoint);
            report.chunks_rewritten += 1;
            report.cells_removed += removed_cells;
            if bytes >= batch_bytes {
                marker.cursor = Some(key.get());
                marker.skipped = report.chunks_skipped;
                commit(
                    client,
                    std::mem::take(&mut batch),
                    std::mem::take(&mut sky),
                    vec![MetaChange {
                        key: MetaKey::ContentRemoval,
                        value: Some(marker_text(&marker)),
                    }],
                )?;
                bytes = 0;
            }
        }
        if last_page {
            break;
        }
    }
    let mut removed = match client.meta_blocking(MetaKey::RemovedBlocks) {
        Ok(Some(text)) => parse_removed(&text).map_err(|e| e.to_string())?,
        Ok(None) => Removed::default(),
        Err(e) => return Err(format!("reading removed_blocks: {e}")),
    };
    // Ids whose pack came back since they were removed are no longer removed (their blocks may
    // be placed again: losing the pack again must ask again).
    removed
        .ids
        .retain(|&id| registry.is(BlockId(id), BlockFlags::UNKNOWN));
    removed.ids.extend(ids.iter().map(|id| id.0));
    removed.removals = removed.removals.saturating_add(1);
    commit(
        client,
        batch,
        sky,
        vec![
            MetaChange {
                key: MetaKey::ContentRemoval,
                value: None,
            },
            MetaChange {
                key: MetaKey::RemovedBlocks,
                value: Some(removed_text(&removed)),
            },
        ],
    )?;
    Ok(report)
}

/// What the stored sky of `chunk` becomes (`chunk_sky`, ADR 0042 step L5) when a removal changes
/// the columns its blocks shade from `before` to `after`; nothing when no row told of it and
/// none is needed. Without it the layers below stay in the shadow of a roof that is gone, for as
/// long as the chunk is not loaded with them.
fn sky_after(
    loads: &ChunkLoads,
    chunk: ChunkKey,
    before: ColumnMask,
    after: ColumnMask,
) -> Result<Option<SkyWrite>, String> {
    let stored = match loads.load_sky_blocking(chunk) {
        Ok(rows) => rows
            .into_iter()
            .find_map(|(key, row)| (key == chunk).then_some(row)),
        // A row that cannot be read is ignored when the chunk loads too.
        Err(DbError::Corrupt { .. }) => None,
        Err(e) => return Err(format!("reading the sky of chunk {:?}: {e}", chunk.pos())),
    };
    let generated = stored.map_or(before, |row| row.generated);
    let row = (after != generated).then_some(SkyRow {
        columns: after,
        generated,
    });
    Ok((stored.is_some() || row.is_some()).then_some(SkyWrite { chunk, row }))
}

fn commit(
    client: &mut game_persistence::DbClient,
    checkpoints: Vec<game_persistence::Checkpoint>,
    sky: Vec<SkyWrite>,
    meta: Vec<MetaChange>,
) -> Result<(), String> {
    let rewrite = Rewrite {
        checkpoints,
        sky,
        meta,
        ..Rewrite::default()
    };
    match client.call_blocking(Request::Rewrite(rewrite)) {
        Ok(Outcome::Rewritten(_)) => Ok(()),
        Ok(other) => Err(format!("unexpected answer {other:?}")),
        Err(e) => Err(format!("writing a batch: {e}")),
    }
}

/// `removed_blocks` read from the probe (absent: none).
fn read_removed(probe: &mut WorldProbe, path: &Path) -> Result<Removed, MissingContentError> {
    let text = probe
        .meta(MetaKey::RemovedBlocks)
        .map_err(|source| MissingContentError::Probe {
            path: path.to_owned(),
            source,
        })?;
    match text {
        Some(text) => parse_removed(&text).map_err(|e| e.at(path, MetaKey::RemovedBlocks)),
        None => Ok(Removed::default()),
    }
}

/// Why a `world_meta` record of this module cannot be read.
#[derive(Debug)]
pub(super) enum RecordError {
    /// A format this build does not know, but a newer one may: never called damaged.
    Newer,
    Damaged(String),
}

impl RecordError {
    fn at(self, path: &Path, key: MetaKey) -> MissingContentError {
        let path = path.to_owned();
        let key = key.as_str();
        match self {
            Self::Newer => MissingContentError::Newer { path, key },
            Self::Damaged(detail) => MissingContentError::Damaged { path, key, detail },
        }
    }
}

impl std::fmt::Display for RecordError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Newer => f.write_str("written by a newer build"),
            Self::Damaged(detail) => f.write_str(detail),
        }
    }
}

/// The format a record declares, read before the rest (a newer one may hold other fields).
fn format_of(text: &str) -> Result<u32, RecordError> {
    #[derive(Deserialize)]
    struct Format {
        format: u32,
    }
    serde_json::from_str::<Format>(text)
        .map(|f| f.format)
        .map_err(|e| RecordError::Damaged(e.to_string()))
}

pub(super) fn parse_marker(text: &str) -> Result<Marker, RecordError> {
    let format = format_of(text)?;
    if format > MARKER_FORMAT {
        return Err(RecordError::Newer);
    }
    let marker: Marker =
        serde_json::from_str(text).map_err(|e| RecordError::Damaged(e.to_string()))?;
    if marker.format != MARKER_FORMAT {
        return Err(RecordError::Damaged(format!("format {}", marker.format)));
    }
    if marker.blocks.is_empty() || marker.blocks.iter().any(|&(id, _)| id == 0) {
        return Err(RecordError::Damaged("it names no block, or air".to_owned()));
    }
    Ok(marker)
}

fn marker_text(marker: &Marker) -> String {
    // A struct of numbers and strings always serializes.
    serde_json::to_string(marker).unwrap_or_default()
}

pub(super) fn parse_removed(text: &str) -> Result<Removed, RecordError> {
    let format = format_of(text)?;
    if format > REMOVED_FORMAT {
        return Err(RecordError::Newer);
    }
    let removed: Removed =
        serde_json::from_str(text).map_err(|e| RecordError::Damaged(e.to_string()))?;
    if removed.format != REMOVED_FORMAT || removed.ids.contains(&0) {
        return Err(RecordError::Damaged(
            "an unknown format, or air removed".to_owned(),
        ));
    }
    Ok(removed)
}

fn removed_text(removed: &Removed) -> String {
    serde_json::to_string(&Removed {
        format: REMOVED_FORMAT,
        ..removed.clone()
    })
    .unwrap_or_default()
}

/// The world's folder id (`worlds_dir/<id>`): what a consent token is bound to.
pub(super) fn folder_id(dir: &Path) -> String {
    dir.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// After a resumed removal: the world's missing content now, which needs consent of its own.
fn still_missing(world: &mut LoadedWorld) -> Result<(), MissingContentError> {
    let path = world.dir.join(DATABASE_FILE);
    let removed = match world.database.0.meta_blocking(MetaKey::RemovedBlocks) {
        Ok(Some(text)) => parse_removed(&text).map_err(|e| e.at(&path, MetaKey::RemovedBlocks))?,
        Ok(None) => Removed::default(),
        Err(e) => {
            return Err(MissingContentError::Removal {
                path,
                detail: e.to_string(),
            });
        }
    };
    let detection =
        MissingContent::detect_in(&world.registry, &world.report.placeholders, &removed.ids());
    if detection.missing.is_empty() {
        return Ok(());
    }
    let token = detection
        .missing
        .token(&folder_id(&world.dir), removed.removals);
    Err(MissingContentError::NeedsConsent {
        world: world.meta.name.clone(),
        missing: detection.missing,
        token,
    })
}

/// A consent token given for a world with nothing missing is refused (the owner's decision of
/// 2026-12-19, ADR 0037): left in a service's command line, it would consent again, unseen,
/// the day the same blocks go missing again.
fn refuse_unused_consent(
    consent: Option<&ConsentToken>,
    world: &str,
) -> Result<(), MissingContentError> {
    match consent {
        Some(_) => Err(MissingContentError::NothingMissing {
            world: world.to_owned(),
        }),
        None => Ok(()),
    }
}

/// `base`, or `base-2`, `base-3`... the first name no backup folder (finished or not) has: two
/// removals within one second never collide.
pub(super) fn free_name(backups: &Path, base: &str) -> String {
    let taken = |name: &str| {
        backups.join(name).exists() || backups.join(format!("{name}{TMP_SUFFIX}")).exists()
    };
    let mut name = base.to_owned();
    let mut suffix = 2u32;
    while taken(&name) {
        name = format!("{base}-{suffix}");
        suffix = suffix.saturating_add(1);
    }
    name
}

/// `20261219-153000` from `2026-12-19T15:30:00Z`.
pub(super) fn stamp(utc: &str) -> String {
    let digits: String = utc.chars().filter(char::is_ascii_digit).collect();
    match (digits.get(..8), digits.get(8..)) {
        (Some(date), Some(time)) => format!("{date}-{time}"),
        _ => digits,
    }
}

/// A removed block in its backup's manifest.
fn removed_row(block: &MissingBlock) -> String {
    format!("({}, {:?})", block.id.0, block.key)
}

/// A backup's [`BACKUP_MANIFEST`]: why it was made (`reason`), what is done to the world after
/// it (a field's name and its rows, RON values), and what it holds, for a person restoring it.
pub(super) fn manifest(
    reason: &str,
    (field, rows): (&str, impl Iterator<Item = String>),
    counts: &BackupCounts,
) -> String {
    let mut text = String::from("// A backup of the world made before the change it names.\n(\n");
    let _ = writeln!(text, "    reason: {reason:?},");
    let _ = writeln!(text, "    made: {:?},", utc_now());
    let _ = writeln!(text, "    {field}: [");
    for row in rows {
        let _ = writeln!(text, "        {row},");
    }
    let _ = writeln!(text, "    ],");
    let rows: Vec<String> = counts
        .rows
        .iter()
        .map(|(table, rows)| format!("{table}: {rows}"))
        .collect();
    let _ = writeln!(text, "    rows: ({}),", rows.join(", "));
    let _ = writeln!(text, "    schema_version: {},", counts.schema_version);
    let _ = writeln!(text, "    chunk_format_version: {CHUNK_FORMAT_VERSION},");
    let _ = writeln!(text, "    build: {:?},", env!("CARGO_PKG_VERSION"));
    text.push_str(")\n");
    text
}

/// What a person reads when a world needs consent: the packs, a few blocks, the consequence,
/// and the dedicated server's command.
fn needs_consent(world: &str, missing: &MissingContent, token: &ConsentToken) -> String {
    let packs: Vec<String> = missing
        .packs()
        .into_iter()
        .map(|(pack, blocks)| format!("{pack} ({blocks})"))
        .collect();
    let names = missing.block_names();
    let shown: Vec<&str> = names.iter().copied().take(NAMED_BLOCKS).collect();
    let more = names.len().saturating_sub(NAMED_BLOCKS);
    let mut text = format!(
        "world {world:?} holds blocks no loaded pack defines: from {}: {}",
        packs.join(", "),
        shown.join(", ")
    );
    if more > 0 {
        let _ = write!(text, " and {more} more");
    }
    let _ = write!(
        text,
        ".\nEnable those packs and start again, or remove the blocks: they become air (what \
         stood on them falls), after a backup of the world in its {BACKUPS_DIR} folder.\n\
         Dedicated server: start it with \
         --remove-missing-content={token}"
    );
    text
}
