//! The files the server sends its players (ADR 0012, amendment of 2026-12-26): the data files
//! of the world's packs (`game_content::assets`), read and hashed once at start-up, so that a
//! player who joins a world with packs it does not have gets their looks.
//!
//! A link is told the hash of the list in `Announce`. It may ask once for the list
//! (`RequestManifest`), then once for the files it lacks (`RequestAssets`). The files go out in
//! parts of [`ASSET_PART_LEN`] bytes, in the list's order: at most `streaming_bytes_per_tick`
//! a tick, and none while `streaming_burst_bytes` of the pre-game channel are not confirmed, so
//! the memory a link costs and its rate depend on nothing it says. Each file asked adds to the
//! time the link has to be ready, at [`SLOWEST_BYTES_PER_TICK`].

use std::collections::{BTreeSet, VecDeque};
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use bevy::prelude::*;
use game_content::assets::{
    AssetError, AssetManifest, DEFINITION_FOLDERS, MAX_ASSET_FILE_BYTES, PACK_FILE, is_asset_path,
    served_form,
};
use game_net::{PreGameChannel, UnconfirmedBytes};
use game_protocol::{
    ASSET_PART_LEN, AssetManifestBytes, AssetPartBytes, AssetSet, PreGameToClient, WireContentHash,
};
use lightyear::prelude::MessageSender;

use super::pre_game::LinkPhase;
use crate::streaming::StreamingLimits;

/// The slowest download a link is given time for: 4 KiB a tick, about 1 Mbit/s at 30 Hz.
const SLOWEST_BYTES_PER_TICK: u64 = 4 * 1024;

/// What a message costs beside the bytes it carries.
const PART_OVERHEAD: usize = 16;

/// The files of the world's packs, as they are sent: built once, at start-up.
#[derive(Resource, Clone, Debug)]
pub struct ServedAssets {
    hash: WireContentHash,
    manifest: AssetManifestBytes,
    /// In the manifest's order, the place a request names.
    files: Vec<Arc<[u8]>>,
}

/// Why the packs' files cannot be served.
#[derive(Debug, thiserror::Error)]
pub enum ServedAssetsError {
    #[error(transparent)]
    Asset(#[from] AssetError),
    #[error("reading `{path}`: {error}")]
    Read { path: String, error: std::io::Error },
}

impl ServedAssets {
    /// The files of `packs`, folders of `content_dir`, that may travel. What may not is left
    /// out; a file or a total past the caps is an error.
    pub fn read(content_dir: &Path, packs: &[String]) -> Result<Self, ServedAssetsError> {
        // From the pack's own folder down, once each: a link on the way to one that is deeper is
        // then seen too.
        let folders: BTreeSet<&str> = (DEFINITION_FOLDERS.iter())
            .filter_map(|folder| folder.split('/').next())
            .chain(["assets"])
            .collect();
        let mut found = Vec::new();
        for pack in packs {
            collect(content_dir, &format!("{pack}/{PACK_FILE}"), &mut found)?;
            for folder in &folders {
                walk(content_dir, &format!("{pack}/{folder}"), &mut found)?;
            }
        }
        let mut manifest = AssetManifest::default();
        for (path, contents) in &found {
            manifest.add(path, contents)?;
        }
        found.sort_by(|a, b| a.0.cmp(&b.0));
        let files = found.into_iter().map(|(_, contents)| contents).collect();
        let encoded = manifest.encode()?;
        // `encode` is within the cap the message has.
        let encoded = AssetManifestBytes::new(encoded)
            .ok_or_else(|| AssetError::Unreadable("too long to send".to_owned()))?;
        Ok(Self {
            hash: WireContentHash(manifest.hash()),
            manifest: encoded,
            files,
        })
    }

    pub(crate) fn hash(&self) -> WireContentHash {
        self.hash
    }

    pub(crate) fn manifest(&self) -> &AssetManifestBytes {
        &self.manifest
    }

    fn len_of(&self, place: u16) -> Option<usize> {
        Some(self.files.get(usize::from(place))?.len())
    }
}

/// Every file under `content_dir/relative` that may travel. No link is followed: a pack must
/// not send a file from elsewhere on this machine.
fn walk(
    content_dir: &Path,
    relative: &str,
    found: &mut Vec<(String, Arc<[u8]>)>,
) -> Result<(), ServedAssetsError> {
    let failed = |error| ServedAssetsError::Read {
        path: relative.to_owned(),
        error,
    };
    let folder = content_dir.join(relative);
    if std::fs::symlink_metadata(&folder).is_ok_and(|meta| meta.is_symlink()) {
        warn!(folder = relative, "a link to a folder is not served");
        return Ok(());
    }
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(failed(error)),
    };
    for entry in entries {
        let entry = entry.map_err(failed)?;
        // A name that is not text is no asset's.
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let inner = format!("{relative}/{name}");
        if entry.file_type().map_err(failed)?.is_dir() {
            // Deeper than any asset's path: nothing there may travel.
            if inner.len() < game_content::assets::MAX_ASSET_PATH_BYTES {
                walk(content_dir, &inner, found)?;
            }
        } else {
            collect(content_dir, &inner, found)?;
        }
    }
    Ok(())
}

/// Reads `content_dir/path` if it is a file that may travel, at most one byte past the cap.
fn collect(
    content_dir: &Path,
    path: &str,
    found: &mut Vec<(String, Arc<[u8]>)>,
) -> Result<(), ServedAssetsError> {
    if !is_asset_path(path) {
        return Ok(());
    }
    let failed = |error| ServedAssetsError::Read {
        path: path.to_owned(),
        error,
    };
    let full = content_dir.join(path);
    match std::fs::symlink_metadata(&full) {
        Ok(meta) if meta.is_file() => {}
        Ok(meta) if meta.is_symlink() => {
            warn!(file = path, "a link to a file is not served");
            return Ok(());
        }
        Ok(_) => return Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(failed(error)),
    }
    let mut contents = Vec::new();
    std::fs::File::open(full)
        .map_err(failed)?
        .take(u64::from(MAX_ASSET_FILE_BYTES) + 1)
        .read_to_end(&mut contents)
        .map_err(failed)?;
    if contents.len() > MAX_ASSET_FILE_BYTES as usize {
        return Err(AssetError::FileTooLarge(path.to_owned()).into());
    }
    let served = served_form(path, &contents)?;
    found.push((path.to_owned(), served.into_owned().into()));
    Ok(())
}

/// What a link asked of the files, and how far it got: on every link awaiting content.
#[derive(Component, Default, Debug)]
pub struct AssetDownload {
    pub(super) manifest_sent: bool,
    asked: bool,
    /// The places still to send, the one being sent first.
    queue: VecDeque<u16>,
    /// The bytes of the first one sent already.
    offset: usize,
    /// The bytes asked in all.
    bytes: u64,
}

impl AssetDownload {
    /// Takes a link's one request. `false` for one out of turn, or naming a file the list does
    /// not have.
    pub(super) fn ask(&mut self, set: &AssetSet, served: &ServedAssets) -> bool {
        if !self.manifest_sent || self.asked {
            return false;
        }
        self.asked = true;
        let mut bytes = 0_u64;
        for place in set.places() {
            let Some(len) = served.len_of(place) else {
                self.queue.clear();
                return false;
            };
            self.queue.push_back(place);
            bytes = bytes.saturating_add(u64::try_from(len).unwrap_or(u64::MAX));
        }
        self.bytes = bytes;
        true
    }

    /// The ticks the files asked add to the time the link has to be ready.
    pub(super) fn ticks_allowed(&self) -> u32 {
        u32::try_from(self.bytes / SLOWEST_BYTES_PER_TICK).unwrap_or(u32::MAX)
    }

    /// The next parts, up to `budget` bytes and at most one part past it.
    fn next_parts(&mut self, served: &ServedAssets, budget: u64) -> Vec<PreGameToClient> {
        let mut parts = Vec::new();
        let mut spent = 0_u64;
        while spent < budget {
            let Some(&place) = self.queue.front() else {
                break;
            };
            let Some(contents) = served.files.get(usize::from(place)) else {
                break;
            };
            let end = contents.len().min(self.offset + ASSET_PART_LEN);
            let Some(bytes) = (contents.get(self.offset..end))
                .and_then(|bytes| AssetPartBytes::new(bytes.to_vec()))
            else {
                break;
            };
            spent = spent.saturating_add((end - self.offset + PART_OVERHEAD) as u64);
            parts.push(PreGameToClient::AssetPart {
                file: place,
                offset: u32::try_from(self.offset).unwrap_or(u32::MAX),
                bytes,
            });
            if end == contents.len() {
                self.queue.pop_front();
                self.offset = 0;
            } else {
                self.offset = end;
            }
        }
        parts
    }
}

/// Every frame, after the pre-game messages: sends each link its next parts, within its budget.
pub(crate) fn send_assets(
    mut links: Query<
        '_,
        '_,
        (
            &LinkPhase,
            &mut AssetDownload,
            &UnconfirmedBytes,
            &mut MessageSender<PreGameToClient>,
        ),
    >,
    served: Option<Res<'_, ServedAssets>>,
    limits: Res<'_, StreamingLimits>,
) {
    let Some(served) = served else {
        return;
    };
    let per_tick = u64::try_from(limits.bytes_per_tick).unwrap_or(u64::MAX);
    let window = u64::try_from(limits.burst_bytes).unwrap_or(u64::MAX);
    for (phase, mut download, unconfirmed, mut sender) in &mut links {
        if download.queue.is_empty() || !matches!(phase, LinkPhase::AwaitingContent { .. }) {
            continue;
        }
        let budget = per_tick.min(window.saturating_sub(unconfirmed.pre_game()));
        for part in download.next_parts(&served, budget) {
            sender.send::<PreGameChannel>(part);
        }
    }
}

#[cfg(test)]
mod tests;
