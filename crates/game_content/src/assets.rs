//! What a server may give a player's client of its packs' files (ADR 0012, "Binary assets"):
//! which paths may travel, their caps, and the manifest both sides hold the files to. Nothing
//! here reads a disk or the network, and a path or a length a peer gave is checked before it
//! is kept. The files are data alone: a pack's looks, and what a client reads beside them so
//! that a pack it does not have loads: its `pack.ron`, its tags, its screens and, of each
//! block file, the tags it names alone ([`served_form`]). What else a definition says stays on
//! the server.

use std::borrow::Cow;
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
/// Most bytes an encoded manifest takes, before and after compression: past what
/// [`MAX_ASSET_FILES`] entries of the longest paths need.
pub const MAX_ASSET_MANIFEST_BYTES: usize = 1024 * 1024;

/// The folders of `<pack>/assets/` whose files travel, with the extensions each may hold: what
/// is not listed never leaves a server, nor is taken from one.
const FOLDERS: [(&str, &[&str]); 13] = [
    ("ambiences", &["ron"]),
    ("animations", &["ron"]),
    ("audio", &["ogg"]),
    ("blocks", &["ron"]),
    ("items", &["ron"]),
    ("lang", &["ron"]),
    ("particles", &["ron"]),
    ("screens", &["ron"]),
    ("skies", &["ron"]),
    ("sound_sets", &["ron"]),
    ("sounds", &["ron"]),
    ("textures", &["png", "mossmeta"]),
    ("ui", &["ron"]),
];

/// The folders of `<pack>/`, `assets/` aside, whose `ron` files travel, each as its path in the
/// pack: the definitions a client reads beside a pack's looks. Those of `blocks` travel reduced ([`served_form`]).
pub const DEFINITION_FOLDERS: [&str; 3] = ["blocks", "tags/blocks", "screens"];

/// Names Windows gives to devices, whatever their extension: no part of a path is one.
const RESERVED: [&str; 24] = [
    "con", "prn", "aux", "nul", "com0", "com1", "com2", "com3", "com4", "com5", "com6", "com7",
    "com8", "com9", "lpt0", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// The file of `<pack>/` that names it.
pub const PACK_FILE: &str = "pack.ron";

/// Whether `path` is one an asset may have: `<pack>/assets/<folder>/.../<name>.<extension>`,
/// `<pack>/<definition folder>/.../<name>.ron` or `<pack>/pack.ron`, every part of it
/// `[a-z0-9_]`, the folder and the extension of those that travel. Such a path stays under the
/// folder it is joined to.
pub fn is_asset_path(path: &str) -> bool {
    if path.len() > MAX_ASSET_PATH_BYTES {
        return false;
    }
    let mut parts = path.split('/');
    let (Some(pack), Some(folder)) = (parts.next(), parts.next()) else {
        return false;
    };
    let mut inside: Vec<&str> = parts.collect();
    let free = |part: &str| !RESERVED.contains(&part);
    if !free(pack) {
        return false;
    }
    let extensions: &[&str] = match folder {
        PACK_FILE => return inside.is_empty() && is_valid_pack_id(pack),
        "assets" => {
            if inside.len() < 2 {
                return false;
            }
            let under = inside.remove(0);
            match FOLDERS.iter().find(|(name, _)| *name == under) {
                Some((_, extensions)) => extensions,
                None => return false,
            }
        }
        _ => {
            let within = DEFINITION_FOLDERS.iter().find_map(|folder| {
                let in_pack = path.strip_prefix(pack)?.strip_prefix('/')?;
                in_pack.strip_prefix(*folder)?.strip_prefix('/')
            });
            let Some(within) = within else {
                return false;
            };
            inside = within.split('/').collect();
            &["ron"]
        }
    };
    let Some((stem, extension)) = inside.pop().and_then(|file| file.split_once('.')) else {
        return false;
    };
    is_valid_pack_id(pack)
        && extensions.contains(&extension)
        && inside
            .into_iter()
            .chain([stem])
            .all(|part| is_valid_name_part(part) && free(part))
}

/// What a server sends of the file at `path` holding `contents`, and what a client compares its
/// own to: a block file reduced to the tags it names, any other file as it is.
pub fn served_form<'a>(path: &str, contents: &'a [u8]) -> Result<Cow<'a, [u8]>, AssetError> {
    if path.split('/').nth(1) != Some("blocks") {
        return Ok(Cow::Borrowed(contents));
    }
    let unreadable = |why: String| AssetError::Unreadable(format!("`{path}`: {why}"));
    let source = std::str::from_utf8(contents).map_err(|error| unreadable(error.to_string()))?;
    let reduced = crate::blocks::tags_alone(source).map_err(|error| unreadable(error.message))?;
    Ok(Cow::Owned(reduced.into_bytes()))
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
    #[error("cannot be read, or written: {0}")]
    Unreadable(String),
}

/// An entry as it is encoded: the path, the length, the hash.
type Line = (String, u32, [u8; 32]);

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

    /// The manifest as it travels: postcard under zstd, at most [`MAX_ASSET_MANIFEST_BYTES`].
    pub fn encode(&self) -> Result<Vec<u8>, AssetError> {
        let unreadable = |error: String| AssetError::Unreadable(error);
        let lines: Vec<Line> = (self.iter())
            .map(|(path, entry)| (path.to_owned(), entry.len, entry.hash))
            .collect();
        let plain = postcard::to_allocvec(&lines).map_err(|error| unreadable(error.to_string()))?;
        zstd::bulk::compress(&plain, 3).map_err(|error| unreadable(error.to_string()))
    }

    /// What [`Self::encode`] wrote, or what a peer says it did: bounded before it is read, and
    /// each entry checked as [`Self::declare`] does.
    pub fn decode(bytes: &[u8]) -> Result<Self, AssetError> {
        let unreadable = |error: String| AssetError::Unreadable(error);
        if bytes.len() > MAX_ASSET_MANIFEST_BYTES {
            return Err(unreadable("too long".to_owned()));
        }
        let plain = zstd::bulk::decompress(bytes, MAX_ASSET_MANIFEST_BYTES)
            .map_err(|error| unreadable(error.to_string()))?;
        let (lines, rest) = postcard::take_from_bytes::<Vec<Line>>(&plain)
            .map_err(|error| unreadable(error.to_string()))?;
        if !rest.is_empty() {
            return Err(unreadable("bytes after its end".to_owned()));
        }
        let mut manifest = Self::default();
        for (path, len, hash) in lines {
            manifest.declare(&path, AssetEntry { len, hash })?;
        }
        Ok(manifest)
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
