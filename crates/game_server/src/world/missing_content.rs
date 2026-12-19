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
use std::path::PathBuf;

use bevy::log::{debug, info, warn};
use game_content::{BlockTableError, ConsentToken, MissingContent};
use game_persistence::{
    BackupCounts, BackupError, ChunkKey, DbError, MAX_CHUNK_KEYS_PAGE, MetaChange, MetaKey,
    Outcome, Request, Rewrite, WorldProbe, remove_stale_backups,
};
use game_voxel::{BlockId, BlockRegistry, CHUNK_FORMAT_VERSION, ChunkRevision, remove_blocks};
use serde::{Deserialize, Serialize};

use super::acquire::{Replayed, replay};
use super::database::{LoadedWorld, OpenedStore, WorldDatabaseError, open_world_database};
use super::folder::{OpenedWorld, WORLD_FILE};
use super::save::checkpoint_from;
use super::{DATABASE_FILE, chunk_data_at, utc_now};
use crate::ServerConfig;

#[cfg(test)]
mod tests;

/// The folder of a world's backups, inside the world's folder (it travels with the world and
/// sits on its volume, so a backup's final rename is atomic).
pub const BACKUPS_DIR: &str = "backups";

/// The end of a removal backup's folder name, after its UTC stamp.
const BACKUP_KIND: &str = "missing-content";

/// The format of the removal marker this build writes and reads.
const MARKER_FORMAT: u32 = 1;

/// How many missing blocks a message names before "and N more".
const NAMED_BLOCKS: usize = 8;

/// A removal under way, as `world_meta`'s `content_removal` holds it (JSON).
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Marker {
    format: u32,
    /// The frozen set: each missing id with its stored key.
    blocks: Vec<(u16, String)>,
    /// The backup's folder name in [`BACKUPS_DIR`].
    backup: String,
    /// The last chunk key of the last committed batch; `None` before the first.
    cursor: Option<i64>,
    /// Chunks skipped so far (unreadable).
    skipped: u64,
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
    Prune(BTreeSet<BlockId>),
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
/// cases but [`MissingContentError::Removal`], where the removal resumes at the next open.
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
    #[error("{}", needs_consent(world, missing))]
    NeedsConsent {
        world: String,
        missing: MissingContent,
    },
    #[error(
        "{}\nThe token given ({given}) is for another set of missing blocks.",
        needs_consent(world, missing)
    )]
    WrongToken {
        world: String,
        missing: MissingContent,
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
    /// The missing content and its token, when consent is what the world needs.
    #[must_use]
    pub fn needs_consent_for(&self) -> Option<&MissingContent> {
        match self {
            Self::NeedsConsent { missing, .. } | Self::WrongToken { missing, .. } => Some(missing),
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
    let mut store = open_world_database(config, opened, content)?;
    apply_removal(plan, &mut store.world, config.removal_batch_bytes())?;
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
        ignore_consent(consent);
        return Ok(RemovalPlan(Plan::Nothing));
    };
    let backups = opened.dir.join(BACKUPS_DIR);
    for stale in remove_stale_backups(&backups)? {
        info!(folder = %stale.display(), "removed an unfinished backup (a crash during it)");
    }
    if let Some(text) = probe.meta(MetaKey::ContentRemoval).map_err(probe_error)? {
        let marker = parse_marker(&text).map_err(|detail| MissingContentError::Damaged {
            path: path.clone(),
            key: MetaKey::ContentRemoval.as_str(),
            detail,
        })?;
        info!(
            blocks = marker.blocks.len(),
            backup = %marker.backup,
            "a removal of missing content was interrupted: it resumes without asking again"
        );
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
    let detection = MissingContent::detect(&blocks, &removed);
    if detection.missing.is_empty() {
        ignore_consent(consent);
        probe.close().map_err(probe_error)?;
        if !detection.restored.is_empty() {
            info!(
                ids = ?detection.restored,
                "blocks removed earlier are defined again: their ids are no longer removed"
            );
        }
        return Ok(RemovalPlan(if detection.removed == removed {
            Plan::Nothing
        } else {
            Plan::Prune(detection.removed)
        }));
    }
    let world = opened.meta.name.clone();
    let missing = detection.missing;
    match consent {
        None => return Err(MissingContentError::NeedsConsent { world, missing }),
        Some(given) if !given.matches(&missing) => {
            return Err(MissingContentError::WrongToken {
                world,
                missing,
                given: given.clone(),
            });
        }
        Some(_) => {}
    }
    let world_ron = fs::read(opened.dir.join(WORLD_FILE)).map_err(|source| BackupError::Io {
        path: opened.dir.join(WORLD_FILE),
        source,
    })?;
    let name = format!("{}-{BACKUP_KIND}", stamp(&utc_now()));
    let backup = probe.back_up(&backups, &name, |counts| {
        vec![
            (WORLD_FILE.to_owned(), world_ron),
            (
                "backup.ron".to_owned(),
                manifest(&missing, counts).into_bytes(),
            ),
        ]
    })?;
    probe.close().map_err(probe_error)?;
    info!(
        folder = %backup.folder.display(),
        blocks = missing.blocks().len(),
        "world backed up before its missing content is removed"
    );
    Ok(RemovalPlan(Plan::Remove {
        marker: Marker {
            format: MARKER_FORMAT,
            blocks: missing
                .blocks()
                .iter()
                .map(|block| (block.id.0, block.key.clone()))
                .collect(),
            backup: name,
            cursor: None,
            skipped: 0,
        },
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
        Plan::Remove { marker, resumed } => {
            let report = remove(marker, resumed, world, batch_bytes).map_err(failed)?;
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
    resumed: bool,
    world: &mut LoadedWorld,
    batch_bytes: usize,
) -> Result<RemovalReport, String> {
    let client = &mut world.database.0;
    let loads = &world.loads.0;
    if !resumed {
        client
            .set_meta_blocking(MetaKey::ContentRemoval, marker_text(&marker))
            .map_err(|e| format!("writing the removal marker: {e}"))?;
    }
    let ids: BTreeSet<BlockId> = marker.blocks.iter().map(|&(id, _)| BlockId(id)).collect();
    let mut report = RemovalReport {
        chunks_skipped: marker.skipped,
        ..RemovalReport::default()
    };
    let mut after = match marker.cursor {
        Some(raw) => Some(cursor_key(raw)?),
        None => None,
    };
    let mut batch = Vec::new();
    let mut bytes = 0usize;
    loop {
        let keys = match client.call_blocking(Request::ChunkKeys {
            after,
            limit: MAX_CHUNK_KEYS_PAGE,
        }) {
            Ok(Outcome::ChunkKeys(keys)) => keys,
            Ok(other) => return Err(format!("unexpected answer {other:?}")),
            Err(e) => return Err(format!("listing chunks: {e}")),
        };
        let last_page = keys.len() < MAX_CHUNK_KEYS_PAGE as usize;
        for key in keys {
            after = Some(key);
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
            let Some(cleaned) =
                remove_blocks(&cells.blocks, cells.parts.as_ref(), |id| ids.contains(&id))
            else {
                continue;
            };
            let next = ChunkRevision(revision.0.wrapping_add(1));
            let message = chunk_data_at(key.pos(), &cleaned.blocks, cleaned.parts.as_ref(), next)
                .map_err(|e| format!("encoding chunk {:?}: {e}", key.pos()))?;
            let checkpoint = checkpoint_from(&message)
                .ok_or_else(|| format!("chunk {:?} makes no checkpoint", key.pos()))?;
            bytes = bytes
                .saturating_add(checkpoint.blob.bytes().len())
                .saturating_add(checkpoint.parts.as_ref().map_or(0, |p| p.bytes().len()));
            batch.push(checkpoint);
            report.chunks_rewritten += 1;
            report.cells_removed += u64::from(cleaned.cells);
            if bytes >= batch_bytes {
                marker.cursor = Some(key.get());
                marker.skipped = report.chunks_skipped;
                commit(
                    client,
                    std::mem::take(&mut batch),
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
        Ok(Some(text)) => parse_removed(&text)?,
        Ok(None) => BTreeSet::new(),
        Err(e) => return Err(format!("reading removed_blocks: {e}")),
    };
    removed.extend(ids);
    commit(
        client,
        batch,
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

fn commit(
    client: &mut game_persistence::DbClient,
    checkpoints: Vec<game_persistence::Checkpoint>,
    meta: Vec<MetaChange>,
) -> Result<(), String> {
    match client.call_blocking(Request::Rewrite(Rewrite { checkpoints, meta })) {
        Ok(Outcome::Rewritten(_)) => Ok(()),
        Ok(other) => Err(format!("unexpected answer {other:?}")),
        Err(e) => Err(format!("writing a batch: {e}")),
    }
}

/// `removed_blocks` read from the probe (absent: none).
fn read_removed(
    probe: &mut WorldProbe,
    path: &std::path::Path,
) -> Result<BTreeSet<BlockId>, MissingContentError> {
    let text = probe
        .meta(MetaKey::RemovedBlocks)
        .map_err(|source| MissingContentError::Probe {
            path: path.to_owned(),
            source,
        })?;
    match text {
        Some(text) => parse_removed(&text).map_err(|detail| MissingContentError::Damaged {
            path: path.to_owned(),
            key: MetaKey::RemovedBlocks.as_str(),
            detail,
        }),
        None => Ok(BTreeSet::new()),
    }
}

fn parse_marker(text: &str) -> Result<Marker, String> {
    let marker: Marker = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if marker.format != MARKER_FORMAT {
        return Err(format!(
            "format {} (this build reads {MARKER_FORMAT})",
            marker.format
        ));
    }
    if marker.blocks.is_empty() || marker.blocks.iter().any(|&(id, _)| id == 0) {
        return Err("it names no block, or air".to_owned());
    }
    if let Some(raw) = marker.cursor {
        cursor_key(raw)?;
    }
    Ok(marker)
}

fn marker_text(marker: &Marker) -> String {
    // A struct of numbers and strings always serializes.
    serde_json::to_string(marker).unwrap_or_default()
}

fn cursor_key(raw: i64) -> Result<ChunkKey, String> {
    ChunkKey::from_raw(raw).ok_or_else(|| format!("cursor {raw} is no chunk key"))
}

fn parse_removed(text: &str) -> Result<BTreeSet<BlockId>, String> {
    let ids: Vec<u16> = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if ids.contains(&0) {
        return Err("air is never removed".to_owned());
    }
    Ok(ids.into_iter().map(BlockId).collect())
}

fn removed_text(removed: &BTreeSet<BlockId>) -> String {
    let ids: Vec<u16> = removed.iter().map(|id| id.0).collect();
    serde_json::to_string(&ids).unwrap_or_default()
}

/// A consent token given for a world with nothing missing: ignored, said once (ADR 0037: a
/// flag left in a service's command line never removes anything else).
fn ignore_consent(consent: Option<&ConsentToken>) {
    if consent.is_some() {
        warn!("a removal token was given but nothing is missing from this world: ignored");
    }
}

/// `20261219-153000` from `2026-12-19T15:30:00Z`.
fn stamp(utc: &str) -> String {
    let digits: String = utc.chars().filter(char::is_ascii_digit).collect();
    match (digits.get(..8), digits.get(8..)) {
        (Some(date), Some(time)) => format!("{date}-{time}"),
        _ => digits,
    }
}

/// The backup's `backup.ron`: why it was made and what it holds, for a person restoring it.
fn manifest(missing: &MissingContent, counts: &BackupCounts) -> String {
    let mut text = String::from("// A backup made before missing content was removed.\n(\n");
    let _ = writeln!(text, "    reason: \"missing content removed\",");
    let _ = writeln!(text, "    made: {:?},", utc_now());
    let _ = writeln!(text, "    removed: [");
    for block in missing.blocks() {
        let _ = writeln!(text, "        ({}, {:?}),", block.id.0, block.key);
    }
    let _ = writeln!(text, "    ],");
    let _ = writeln!(
        text,
        "    rows: (block_names: {}, chunks: {}, chunk_edits: {}),",
        counts.block_names, counts.chunks, counts.chunk_edits
    );
    let _ = writeln!(text, "    schema_version: {},", counts.schema_version);
    let _ = writeln!(text, "    chunk_format_version: {CHUNK_FORMAT_VERSION},");
    let _ = writeln!(text, "    build: {:?},", env!("CARGO_PKG_VERSION"));
    text.push_str(")\n");
    text
}

/// What a person reads when a world needs consent: the packs, a few blocks, the consequence,
/// and the dedicated server's command.
fn needs_consent(world: &str, missing: &MissingContent) -> String {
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
        ".\nEnable those packs and start again, or remove the blocks: they become air, after \
         a backup of the world in its {BACKUPS_DIR} folder.\nDedicated server: start it with \
         --remove-missing-content={}",
        missing.token()
    );
    text
}
