//! What a server may give a player's client of its packs' files (ADR 0012, "Binary assets"):
//! which paths may travel, their caps, and the manifest both sides hold the files to. Nothing
//! here reads a disk or the network, and a path or a length a peer gave is checked before it
//! is kept.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use game_voxel::registry::is_valid_name_part;

use crate::pack::is_valid_pack_id;

/// Most files one manifest lists.
pub const MAX_ASSET_FILES: usize = 4096;
/// Most bytes one file holds.
pub const MAX_ASSET_FILE_BYTES: u32 = 1024 * 1024;
/// Most bytes the files of one manifest hold together.
pub const MAX_ASSET_TOTAL_BYTES: u64 = 64 * 1024 * 1024;
/// Most bytes a path takes.
pub const MAX_ASSET_PATH_BYTES: usize = 160;

/// The folders of `<pack>/assets/` whose files travel, with the extensions each may hold: what
/// is not listed never leaves a server, nor is taken from one.
const FOLDERS: [(&str, &[&str]); 7] = [
    ("animations", &["ron"]),
    ("blocks", &["ron"]),
    ("items", &["ron"]),
    ("lang", &["ron"]),
    ("screens", &["ron"]),
    ("textures", &["png", "mossmeta"]),
    ("ui", &["ron"]),
];

/// Whether `path` is one an asset may have: `<pack>/assets/<folder>/.../<name>.<extension>`,
/// every part of it `[a-z0-9_]`, the folder and the extension of those that travel. Such a path
/// stays under the folder it is joined to.
pub fn is_asset_path(path: &str) -> bool {
    if path.len() > MAX_ASSET_PATH_BYTES {
        return false;
    }
    let mut parts = path.split('/');
    let (Some(pack), Some("assets"), Some(folder)) = (parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    let mut inside: Vec<&str> = parts.collect();
    let Some((stem, extension)) = inside.pop().and_then(|file| file.split_once('.')) else {
        return false;
    };
    is_valid_pack_id(pack)
        && FOLDERS
            .iter()
            .any(|(name, extensions)| *name == folder && extensions.contains(&extension))
        && inside.into_iter().chain([stem]).all(is_valid_name_part)
}

/// What a manifest says of one file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AssetEntry {
    /// Its length in bytes.
    pub len: u32,
    /// The BLAKE3 hash of its bytes.
    pub hash: [u8; 32],
}

impl AssetEntry {
    /// What `bytes` are; `None` for more than a manifest may count.
    pub fn of(bytes: &[u8]) -> Option<Self> {
        let len = u32::try_from(bytes.len()).ok()?;
        Some(Self {
            len,
            hash: *blake3::hash(bytes).as_bytes(),
        })
    }
}

/// Why a file or an entry is refused.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum AssetError {
    /// Holds the start of the path, cut to the longest a path may be.
    #[error("`{0}` is not a path an asset may have")]
    Path(String),
    #[error("`{0}` is listed twice")]
    Twice(String),
    #[error("`{0}`: at most {MAX_ASSET_FILE_BYTES} bytes a file")]
    FileTooLarge(String),
    #[error("at most {MAX_ASSET_FILES} files")]
    TooManyFiles,
    #[error("at most {MAX_ASSET_TOTAL_BYTES} bytes of files")]
    TooManyBytes,
    #[error("`{0}` is not in the manifest")]
    Unlisted(String),
    #[error("`{0}` does not hold what the manifest says")]
    Mismatch(String),
}

/// The files that travel, by path, each with its length and hash: what a server builds from its
/// packs, and what a client holds a server to. Within every cap at all times.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct AssetManifest {
    files: BTreeMap<String, AssetEntry>,
    bytes: u64,
}

impl AssetManifest {
    /// Lists `path` as declared, what a client is told: refused, changing nothing, for a path
    /// no asset may have, one listed already, or past a cap.
    pub fn declare(&mut self, path: &str, entry: AssetEntry) -> Result<(), AssetError> {
        if !is_asset_path(path) {
            let start = path.chars().take(MAX_ASSET_PATH_BYTES / 4).collect();
            return Err(AssetError::Path(start));
        }
        if entry.len > MAX_ASSET_FILE_BYTES {
            return Err(AssetError::FileTooLarge(path.to_owned()));
        }
        if self.files.len() >= MAX_ASSET_FILES {
            return Err(AssetError::TooManyFiles);
        }
        let bytes = self.bytes.saturating_add(u64::from(entry.len));
        if bytes > MAX_ASSET_TOTAL_BYTES {
            return Err(AssetError::TooManyBytes);
        }
        match self.files.entry(path.to_owned()) {
            Entry::Occupied(_) => Err(AssetError::Twice(path.to_owned())),
            Entry::Vacant(place) => {
                place.insert(entry);
                self.bytes = bytes;
                Ok(())
            }
        }
    }

    /// Lists `path` holding `contents`, what a server does.
    pub fn add(&mut self, path: &str, contents: &[u8]) -> Result<(), AssetError> {
        let entry =
            AssetEntry::of(contents).ok_or_else(|| AssetError::FileTooLarge(path.to_owned()))?;
        self.declare(path, entry)
    }

    /// Whether `contents` are the file listed at `path`: before anything is kept of them.
    pub fn check(&self, path: &str, contents: &[u8]) -> Result<(), AssetError> {
        let listed = self.files.get(path).ok_or_else(|| {
            AssetError::Unlisted(path.chars().take(MAX_ASSET_PATH_BYTES / 4).collect())
        })?;
        if AssetEntry::of(contents).as_ref() == Some(listed) {
            Ok(())
        } else {
            Err(AssetError::Mismatch(path.to_owned()))
        }
    }

    /// The files, in path order.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, AssetEntry)> {
        self.files
            .iter()
            .map(|(path, entry)| (path.as_str(), *entry))
    }

    /// How many files it lists.
    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// Whether it lists no file.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// How many bytes its files hold together.
    pub fn total_bytes(&self) -> u64 {
        self.bytes
    }

    /// One hash for the whole manifest: the same files, the same hash, on every machine.
    pub fn hash(&self) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        for (path, entry) in &self.files {
            // A path is at most `MAX_ASSET_PATH_BYTES` long: its length is one byte.
            hasher.update(&[u8::try_from(path.len()).unwrap_or(u8::MAX)]);
            hasher.update(path.as_bytes());
            hasher.update(&entry.len.to_le_bytes());
            hasher.update(&entry.hash);
        }
        *hasher.finalize().as_bytes()
    }
}

#[cfg(test)]
mod tests;
