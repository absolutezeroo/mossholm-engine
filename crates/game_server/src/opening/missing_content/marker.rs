//! The two records of a removal in the world's database: the marker it resumes from, and the blocks
//! already removed.

use std::collections::BTreeSet;
use std::path::Path;

use game_persistence::{MetaKey, WorldProbe};
use game_voxel::BlockId;
use serde::{Deserialize, Serialize};

use super::MissingContentError;

/// The format of the removal marker this build writes and reads.
pub(super) const MARKER_FORMAT: u32 = 1;

/// The format of `removed_blocks` this build writes and reads.
pub(super) const REMOVED_FORMAT: u32 = 1;

/// A removal under way, as `world_meta`'s `content_removal` holds it (JSON).
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::opening) struct Marker {
    pub(super) format: u32,
    /// The frozen set: each missing id with its stored key.
    pub(in crate::opening) blocks: Vec<(u16, String)>,
    /// The backup's folder name in [`BACKUPS_DIR`](super::BACKUPS_DIR).
    pub(in crate::opening) backup: String,
    /// The last chunk key of the last committed batch; `None` before the first.
    pub(in crate::opening) cursor: Option<i64>,
    /// Chunks skipped so far (unreadable).
    pub(super) skipped: u64,
}

/// What `world_meta`'s `removed_blocks` holds (JSON): how many removals the world accepted
/// (part of every consent token, so a token never consents twice) and the ids they removed
/// that are still placeholders.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::opening) struct Removed {
    pub(super) format: u32,
    pub(in crate::opening) removals: u64,
    pub(super) ids: BTreeSet<u16>,
}

impl Removed {
    pub(in crate::opening) fn ids(&self) -> BTreeSet<BlockId> {
        self.ids.iter().copied().map(BlockId).collect()
    }
}

/// `removed_blocks` read from the probe (absent: none).
pub(super) fn read_removed(
    probe: &mut WorldProbe,
    path: &Path,
) -> Result<Removed, MissingContentError> {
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
pub(in crate::opening) enum RecordError {
    /// A format this build does not know, but a newer one may: never called damaged.
    Newer,
    Damaged(String),
}

impl RecordError {
    pub(super) fn at(self, path: &Path, key: MetaKey) -> MissingContentError {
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

pub(in crate::opening) fn parse_marker(text: &str) -> Result<Marker, RecordError> {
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

pub(super) fn marker_text(marker: &Marker) -> String {
    // A struct of numbers and strings always serializes.
    serde_json::to_string(marker).unwrap_or_default()
}

pub(in crate::opening) fn parse_removed(text: &str) -> Result<Removed, RecordError> {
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

pub(super) fn removed_text(removed: &Removed) -> String {
    serde_json::to_string(&Removed {
        format: REMOVED_FORMAT,
        ..removed.clone()
    })
    .unwrap_or_default()
}
