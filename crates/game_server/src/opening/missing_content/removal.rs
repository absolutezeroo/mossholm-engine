//! The removal itself: every missing block turned into air, a batch at a time.

use std::collections::BTreeSet;

use bevy::log::{debug, info, warn};
use game_content::missing::MissingContent;
use game_persistence::{
    Checkpoint, ChunkKey, ChunkLoads, DbError, MAX_CHUNK_KEYS_PAGE, MetaChange, MetaKey, Outcome,
    Request, Rewrite, SkyRow, SkyWrite,
};
use game_voxel::{
    BlockFlags, BlockId, ChunkRevision,
    chunk::{ColumnMask, remove_blocks, remove_fluids},
    light::blocker_columns,
};

use super::marker::removed_text;
use super::{
    Marker, MissingContentError, Plan, RemovalPlan, RemovalReport, Removed, folder_id, marker_text,
    parse_removed,
};
use crate::opening::database::LoadedWorld;
use crate::world::acquire::{Replayed, replay};
use crate::world::save::checkpoint_from;
use crate::world::{DATABASE_FILE, chunk_data_at};

/// What a rewritten chunk costs a batch besides its bytes: the page its row touches at least
/// (the world file's page size), so a batch of nearly empty chunks stays bounded too.
const ROW_COST: usize = 4_096;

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
            // The message knows the place alone: the row goes back under the key it was read from.
            let checkpoint = Checkpoint {
                chunk: key,
                ..checkpoint_from(&message)
                    .ok_or_else(|| format!("chunk {:?} makes no checkpoint", key.pos()))?
            };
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

/// What the stored sky of `chunk` becomes (`chunk_sky`, ADR 0042) when a removal changes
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

pub(super) fn commit(
    client: &mut game_persistence::DbClient,
    checkpoints: Vec<Checkpoint>,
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

/// After a resumed removal: the world's missing content now, which needs consent of its own.
pub(super) fn still_missing(world: &mut LoadedWorld) -> Result<(), MissingContentError> {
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
