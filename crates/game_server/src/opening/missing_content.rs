//! A world's missing content (ADR 0037): blocks of its table no loaded pack defines, removed
//! only with a person's consent, after a verified backup. Both binaries open a world through
//! [`open_world_store`]: between `open_world` (the lock, `world.ron`) and the world database's
//! first write, [`check_missing_content`] looks at the closed database read-only
//! (`game_persistence::WorldProbe`), and, when blocks are missing, requires the consent token
//! of exactly that set ([`game_content::missing::MissingContent::token`]) before it backs the world up;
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

mod backup;
mod error;
mod marker;
mod removal;

use std::fs;
use std::path::Path;

use bevy::log::{info, warn};
use game_content::missing::{ConsentToken, MissingContent};
use game_persistence::{
    BackupError, MetaKey, WorldProbe, latest_schema_version, remove_stale_backups,
    set_meta_before_open,
};
use game_voxel::BlockRegistry;

use crate::opening::database::{OpenedStore, WorldDatabaseError, open_world_database};
use crate::world::WorldStoreSettings;
use crate::world::folder::{OpenedWorld, WORLD_FILE};
use crate::world::started::refuse_lost_database;
use crate::world::{DATABASE_FILE, utc_now};

pub use backup::BACKUPS_DIR;
use backup::{BACKUP_KIND, removed_row};
pub(super) use backup::{BACKUP_MANIFEST, back_up_open_world, folder_id};
use backup::{free_name, manifest, stamp};
pub use error::MissingContentError;
use marker::{MARKER_FORMAT, marker_text, read_removed};
pub(super) use marker::{Marker, Removed, parse_marker, parse_removed};
pub use removal::apply_removal;
use removal::still_missing;

#[cfg(test)]
pub(crate) mod tests;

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
    let blocks = game_content::blocks::assign_block_ids(content, &table).map_err(|source| {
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

/// Opens a world's database as [`open_world_database`] does, with its missing content checked
/// first and removed after (module doc): the one way both binaries open a world. `consent` is
/// the token a person gave (the dedicated server's `--remove-missing-content`, the single
/// player's panel); without the right one, a world with missing content does not open and
/// nothing is written to it.
pub fn open_world_store(
    settings: &WorldStoreSettings,
    opened: OpenedWorld,
    content: &BlockRegistry,
    consent: Option<&ConsentToken>,
) -> Result<OpenedStore, MissingContentError> {
    let plan = check_missing_content(&opened, content, consent)?;
    let resumed = matches!(plan.0, Plan::Remove { resumed: true, .. });
    let mut store = open_world_database(settings, opened, content)?;
    apply_removal(plan, &mut store.world, settings.removal_batch_bytes)?;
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
    let blocks = game_content::blocks::assign_block_ids(content, &table).map_err(|source| {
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
