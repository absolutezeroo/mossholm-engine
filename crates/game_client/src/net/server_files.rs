//! The files a server sends (ADR 0012, amendment of 2026-12-26): which of them this client
//! lacks, their parts put back together and checked, the cache they are kept in by hash, and
//! the folder a session then reads its packs from (`server_content`).
//!
//! Nothing is written before its hash matches the server's list, and a path of that list is one
//! `game_content::assets` accepts, so it stays under the folder it is joined to. A file is
//! asked for only when neither the program's content nor the cache has its bytes; the program's
//! own block files are compared as a server sends them (`served_form`).
//!
//! Planning ([`Fetch::new`]) and building the folder ([`Fetch::session_folder`]) read and write
//! many files: the handshake runs them on the I/O pool.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::SystemTime;

use bevy::log::{debug, warn};
use bevy::prelude::Resource;
use game_content::assets::{
    AssetEntry, AssetError, AssetManifest, MAX_ASSET_FILE_BYTES, is_asset_path, served_form,
};
use game_protocol::AssetSet;

/// Where the server's files are kept and how much of them stays, and the content folder the
/// program started with. Without a place to keep them, a server with files cannot be joined.
#[derive(Resource, Clone, Debug)]
pub(crate) struct ServerFiles {
    pub(crate) program: PathBuf,
    pub(crate) store: Option<PathBuf>,
}

/// Why the server's files cannot be used.
#[derive(Debug, thiserror::Error)]
pub(crate) enum FetchError {
    #[error(transparent)]
    Asset(#[from] AssetError),
    #[error("a part of a file that was not asked, or out of order")]
    OutOfOrder,
    #[error("the files could not be kept: {0}")]
    Kept(#[from] io::Error),
    #[error("`{0}` is missing from the cache")]
    Missing(String),
    #[error("there is no folder to keep them in")]
    NoFolder,
}

/// A folder made for a session, removed with what it holds once nothing keeps this: whether it
/// was never drawn, was half written, or the session ended.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct SessionFolder(PathBuf);

impl SessionFolder {
    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for SessionFolder {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0)
            && error.kind() != io::ErrorKind::NotFound
        {
            debug!(%error, "the session folder stays until it is pruned");
        }
    }
}

/// What a file of the cache costs of the budget at least: a block of the disk.
const LEAST_FILE_COST: u64 = 4096;

/// Where the files are kept: `files/<hash>` for each, `sessions/<process>-<number>` for the
/// folders sessions read.
#[derive(Clone, Debug)]
pub(crate) struct Store {
    dir: PathBuf,
}

/// How long the session folder of a program that left is kept.
const SESSION_KEPT_SECS: u64 = 7 * 24 * 60 * 60;

fn hex(hash: &[u8; 32]) -> String {
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// What the program's own `content` sends as `path`, if it is what `entry` says.
fn local(content: &Path, path: &str, entry: AssetEntry) -> Option<Vec<u8>> {
    let file = fs::File::open(content.join(path)).ok()?;
    let mut contents = Vec::new();
    file.take(u64::from(MAX_ASSET_FILE_BYTES) + 1)
        .read_to_end(&mut contents)
        .ok()?;
    let served = served_form(path, &contents).ok()?;
    (AssetEntry::of(&served) == Some(entry)).then(|| served.into_owned())
}

/// The bytes of `path` if it holds what `entry` says; no more than that is read of another file.
fn matching(path: &Path, entry: AssetEntry) -> Option<Vec<u8>> {
    let file = fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() != u64::from(entry.len) {
        return None;
    }
    let mut contents = Vec::new();
    file.take(u64::from(entry.len))
        .read_to_end(&mut contents)
        .ok()?;
    (AssetEntry::of(&contents) == Some(entry)).then_some(contents)
}

impl Store {
    pub(crate) fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// Where the folders sessions read are made.
    pub(crate) fn sessions(&self) -> PathBuf {
        self.dir.join("sessions")
    }

    fn file(&self, entry: AssetEntry) -> PathBuf {
        self.dir.join("files").join(hex(&entry.hash))
    }

    /// The file kept for `entry`, checked again: a damaged one counts as none.
    fn get(&self, entry: AssetEntry) -> Option<Vec<u8>> {
        let path = self.file(entry);
        let contents = matching(&path, entry)?;
        // Read now: the last to be pruned.
        if let Ok(file) = fs::File::options().append(true).open(&path) {
            let _ = file.set_modified(SystemTime::now());
        }
        Some(contents)
    }

    /// Keeps `contents`, whole or not at all (another program may share the folder).
    fn put(&self, entry: AssetEntry, contents: &[u8]) -> io::Result<()> {
        let path = self.file(entry);
        fs::create_dir_all(self.dir.join("files"))?;
        let part = path.with_extension(std::process::id().to_string());
        fs::write(&part, contents)?;
        fs::rename(&part, &path)
    }

    /// [`Self::put`], a failure only costing the next download.
    pub(crate) fn keep(&self, entry: AssetEntry, contents: &[u8]) {
        if let Err(error) = self.put(entry, contents) {
            warn!(%error, "a file of the server is not kept");
        }
    }

    /// Removes the files read longest ago until at most `budget` bytes stay, none of `keep`,
    /// and the session folders a program left long ago.
    pub(crate) fn prune(&self, budget: u64, keep: &AssetManifest) {
        let kept: HashSet<String> = keep.iter().map(|(_, entry)| hex(&entry.hash)).collect();
        let entries = fs::read_dir(self.dir.join("files")).into_iter().flatten();
        let mut files: Vec<(SystemTime, u64, PathBuf, bool)> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let meta = entry.metadata().ok()?;
                let name = entry.file_name().into_string().ok()?;
                let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                let cost = meta.len().max(LEAST_FILE_COST);
                Some((modified, cost, entry.path(), kept.contains(&name)))
            })
            .collect();
        files.sort_by_key(|(modified, ..)| *modified);
        let mut total: u64 = files.iter().map(|(_, len, ..)| len).sum();
        for (_, len, path, keep) in files {
            if total <= budget {
                break;
            }
            if !keep && fs::remove_file(path).is_ok() {
                total = total.saturating_sub(len);
            }
        }
        let Ok(sessions) = fs::read_dir(self.sessions()) else {
            return;
        };
        for session in sessions.filter_map(Result::ok) {
            let left = (session.metadata().ok())
                .and_then(|meta| meta.modified().ok())
                .and_then(|modified| modified.elapsed().ok())
                .is_some_and(|age| age.as_secs() > SESSION_KEPT_SECS);
            if left {
                let _ = fs::remove_dir_all(session.path());
            }
        }
    }
}

/// The files being asked of a server, one after the other in its list's order.
#[derive(Debug)]
pub(crate) struct Fetch {
    manifest: AssetManifest,
    /// The list, by place.
    files: Vec<(String, AssetEntry)>,
    /// The places still to come.
    missing: VecDeque<u16>,
    /// The bytes of the first one, so far.
    part: Vec<u8>,
    /// Those that came whole, by hash: the folder is built of them, whatever the cache holds.
    fetched: HashMap<[u8; 32], Arc<[u8]>>,
    received: u64,
    total: u64,
}

impl Fetch {
    /// What of `manifest` neither `content` nor `store` holds.
    pub(crate) fn new(manifest: AssetManifest, content: &Path, store: Option<&Store>) -> Self {
        let files: Vec<(String, AssetEntry)> = (manifest.iter())
            .map(|(path, entry)| (path.to_owned(), entry))
            .collect();
        let mut asked = HashSet::new();
        let mut missing = VecDeque::new();
        let mut total = 0_u64;
        for (place, (path, entry)) in files.iter().enumerate() {
            // The same bytes twice are asked once.
            if local(content, path, *entry).is_some()
                || store.and_then(|store| store.get(*entry)).is_some()
                || !asked.insert(entry.hash)
            {
                continue;
            }
            // A manifest lists at most 4096 files.
            if let Ok(place) = u16::try_from(place) {
                missing.push_back(place);
                total = total.saturating_add(u64::from(entry.len));
            }
        }
        Self {
            manifest,
            files,
            missing,
            part: Vec::new(),
            fetched: HashMap::new(),
            received: 0,
            total,
        }
    }

    /// What to ask the server for; `None` when nothing is missing.
    pub(crate) fn request(&self) -> Option<AssetSet> {
        (!self.missing.is_empty()).then(|| AssetSet::of(self.missing.iter().copied()))
    }

    /// The bytes received, of those asked.
    pub(crate) fn progress(&self) -> (u64, u64) {
        (self.received, self.total)
    }

    pub(crate) fn is_done(&self) -> bool {
        self.missing.is_empty()
    }

    /// Takes the next part. A file is returned once it is whole and holds what the list says,
    /// for [`Store::keep`]: nothing is written here, on the frame.
    pub(crate) fn part(
        &mut self,
        file: u16,
        offset: u32,
        bytes: &[u8],
    ) -> Result<Option<(AssetEntry, Arc<[u8]>)>, FetchError> {
        if self.missing.front() != Some(&file) || usize::try_from(offset) != Ok(self.part.len()) {
            return Err(FetchError::OutOfOrder);
        }
        let Some((path, entry)) = self.files.get(usize::from(file)) else {
            return Err(FetchError::OutOfOrder);
        };
        let len = usize::try_from(entry.len).map_err(|_| FetchError::OutOfOrder)?;
        // A part of nothing is only how a file of no byte comes.
        if self.part.len() + bytes.len() > len || (bytes.is_empty() && len > 0) {
            return Err(AssetError::Mismatch(path.clone()).into());
        }
        self.part.extend_from_slice(bytes);
        self.received = self.received.saturating_add(bytes.len() as u64);
        if self.part.len() < len {
            return Ok(None);
        }
        self.manifest.check(path, &self.part)?;
        let contents: Arc<[u8]> = std::mem::take(&mut self.part).into();
        self.fetched.insert(entry.hash, Arc::clone(&contents));
        let whole = (*entry, contents);
        self.missing.pop_front();
        Ok(Some(whole))
    }

    /// The list, for [`Store::prune`].
    pub(crate) fn manifest(&self) -> &AssetManifest {
        &self.manifest
    }

    /// The folder the session reads its packs from: `None` when `content` holds every file the
    /// server listed. Else a new folder holding, for each pack listed, the server's files, and
    /// beside them what `content` has of that pack that no server sends (models, the whole
    /// definitions of items).
    pub(crate) fn session_folder(
        &self,
        content: &Path,
        store: Option<&Store>,
    ) -> Result<Option<SessionFolder>, FetchError> {
        let same = |(path, entry): &(String, AssetEntry)| local(content, path, *entry).is_some();
        if self.files.iter().all(same) {
            return Ok(None);
        }
        let store = store.ok_or(FetchError::NoFolder)?;
        // Never a folder used before: what was loaded from one is not taken for another's.
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let folder = store
            .sessions()
            .join(format!("{}-{number}", std::process::id()));
        match fs::remove_dir_all(&folder) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
        let packs: HashSet<&str> = (self.files.iter())
            .filter_map(|(path, _)| path.split('/').next())
            .collect();
        let folder = SessionFolder(folder);
        for pack in packs {
            copy_the_rest(content, pack, folder.path())?;
        }
        for (path, entry) in &self.files {
            let target = folder.path().join(path);
            if let Some(contents) = self.fetched.get(&entry.hash) {
                write(&target, contents)?;
                continue;
            }
            let contents = local(content, path, *entry)
                .or_else(|| store.get(*entry))
                .ok_or_else(|| FetchError::Missing(path.clone()))?;
            write(&target, &contents)?;
        }
        Ok(Some(folder))
    }
}

fn write(path: &Path, contents: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, contents)
}

/// Copies under `folder` what `content/relative` holds that is not a file a server sends. A link
/// to a folder is not followed.
fn copy_the_rest(content: &Path, relative: &str, folder: &Path) -> io::Result<()> {
    let entries = match fs::read_dir(content.join(relative)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let inner = format!("{relative}/{name}");
        if entry.file_type()?.is_dir() {
            copy_the_rest(content, &inner, folder)?;
        } else if !is_asset_path(&inner) && content.join(&inner).is_file() {
            write(&folder.join(&inner), &fs::read(content.join(&inner))?)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
