//! The world store (step M0-5 of `reports/First game menu M0.md`): the worlds of a worlds
//! folder as a menu sees them, created, renamed, copied and deleted. Plain Rust, no Bevy: the `game` binary runs
//! it off the main thread and hands the menu plain data.
//!
//! - [`list`]: every world folder (a valid folder id holding a `world.ron`), its display name
//!   (`world.ron`'s `name`), when it was last played (the modification time of its
//!   `world.sqlite`, else of its `world.ron`: `world.ron` stays written once, ADR 0020) and
//!   whether it can be opened ([`WorldStatus`]), most recently played first.
//! - [`create`]: a new world from a display name ([`validate_display_name`]) and an optional
//!   seed (random when absent): its folder id is derived from the name ([`folder_id`], a
//!   numbered suffix when taken), and its `world.ron` written through the same path a server's
//!   first start uses (`open_or_create`). Its database is made at its first start.
//! - [`rename`]: gives a world another name to show (`super::label`); its folder keeps its own.
//! - [`copy`]: a verified copy of a world beside it, that is a world all at once (`copying.rs`).
//! - [`delete`]: removes a world's folder, refused while a game or a server holds it. It first
//!   renames `world.ron` to a marker ([`DELETING_FILE`]), so a deletion stopped half way (a
//!   file another program has open) never leaves a world that opens again with part of its
//!   data, nor data the menu can no longer reach: such a folder lists as
//!   [`WorldStatus::PartlyDeleted`] and a later `delete` finishes it.
//!
//! These calls try the world's lock (to report or to refuse a held world): the `game` binary
//! runs them one at a time and never while it starts a world, or that start could find the
//! lock briefly taken and refuse ("already open").

mod copying;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::fs::{self, OpenOptions, TryLockError};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use game_content::config::{ConfigOrigin, Sourced};
use game_content::pack::OnDeath;
use game_persistence::{BackupError, DbError, MetaKey, failpoints, retry_refused};
use game_voxel::BlockRegistry;

use super::folder::{
    self, LOCK_FILE, MAX_WORLD_NAME_LEN, PackWorldgen, WORLD_FILE, WorldFolderError, WorldLock,
    WorldRequest, validate_world_name,
};
use super::preview::{self, PreviewStamp};
use super::started::LostDatabase;
use super::{DATABASE_FILE, label};

pub use copying::{COPYING_FILE, CopiedWorld, copy, remove_stale_copies};

/// Longest display name, in characters.
pub const MAX_DISPLAY_NAME_CHARS: usize = 32;
/// The folder id of a name with nothing to keep (`"!!!"`, an all-symbol name).
const FALLBACK_ID: &str = "world";
/// What a world folder holds while [`delete`] removes it: `world.ron`, renamed. A server
/// refuses such a folder (a file other than the lock, `refuse_foreign_files`).
pub const DELETING_FILE: &str = "world.deleting";
/// Room kept for a numbered suffix (`-999`) in a derived folder id.
const SUFFIX_ROOM: usize = 4;
/// Folder ids tried for one name (`id`, `id-2`, ... `id-999`).
const MAX_SUFFIX: u32 = 999;

/// Kill points (`game_persistence::failpoints`) of [`create`], before those of
/// `folder::write_atomic`: the folder claimed, empty.
const CLAIMED: &str = "store.claimed";
/// Those of [`delete`], in order: `world.ron` renamed to the marker; one entry removed (reached
/// once for each); the marker removed; the lock file removed, the folder empty.
const MARKED: &str = "store.marked";
const ENTRY_REMOVED: &str = "store.entry_removed";
const MARKER_REMOVED: &str = "store.marker_removed";
const LOCK_REMOVED: &str = "store.lock_removed";

/// A world of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldEntry {
    /// Its folder name: what opens, plays and deletes it.
    pub id: String,
    /// The name to show.
    pub name: String,
    /// When it was last played (or created, if never), from the file system.
    pub last_played: Option<SystemTime>,
    pub status: WorldStatus,
    /// Whether it allows cheats (its `world.ron`; `false` when unreadable).
    pub allow_cheats: bool,
    /// The mode its players start in (its `world.ron`, ADR 0099; `None` when unreadable, or older than modes are).
    pub mode: Option<String>,
    /// The game pack it was made with (its `world.ron`, ADR 0039; `None` when unreadable): a
    /// caller loads it, with `packs`, before looking at its content.
    pub game_pack: Option<String>,
    /// The add-on packs it plays with (its `world.ron`, ADR 0072; none when unreadable).
    pub packs: BTreeSet<String>,
    /// Whether a cheat was ever used in it (its database's `cheats_used`, read without opening
    /// it; `false` when never started or unreadable: one world's database never hides the list).
    pub cheats_used: bool,
    /// Its picture, when it has one (`super::preview`): nothing of it was read.
    pub preview: Option<PreviewStamp>,
}

/// Whether a listed world can be opened now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorldStatus {
    Ready,
    /// Another game or server holds it.
    Locked,
    /// Its `world.ron` cannot be read by this build, a newer version of the world generator
    /// made it, or its lock cannot be checked (the reason).
    Unreadable(String),
    /// A deletion stopped before its end (a file was in use): delete it again.
    PartlyDeleted,
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("{0}")]
    InvalidName(String),
    #[error("there is no world `{0}`")]
    NotFound(String),
    #[error("every folder name for this world is taken (`{0}` to `{0}-{MAX_SUFFIX}`)")]
    NoFreeId(String),
    #[error("drawing a random seed: {0}")]
    Random(String),
    #[error(
        "`{0}` is a link to another folder: use the file explorer (the menu never changes what a \
         link points to)"
    )]
    Link(String),
    #[error("this world cannot be read: {0}")]
    Unreadable(String),
    #[error("the removal of its missing content was interrupted: play it once first")]
    RemovalInterrupted,
    #[error(transparent)]
    Lost(#[from] LostDatabase),
    #[error("reading the world's database: {0}")]
    Database(#[from] DbError),
    #[error("copying the world's database: {0}")]
    Copy(#[from] BackupError),
    #[error("{action} {}: {source}", .path.display())]
    Io {
        action: &'static str,
        path: PathBuf,
        source: io::Error,
    },
    #[error(transparent)]
    Folder(#[from] WorldFolderError),
}

fn io_error(action: &'static str, path: &Path) -> impl FnOnce(io::Error) -> StoreError {
    let path = path.to_owned();
    move |source| StoreError::Io {
        action,
        path,
        source,
    }
}

/// A name the player typed, trimmed: 1 to [`MAX_DISPLAY_NAME_CHARS`] characters, at least one
/// of them visible, no control or invisible formatting character ([`is_hidden`]: line
/// breaks, text direction overrides, zero width characters would break or disguise the
/// list). Any script and any symbol otherwise.
pub fn validate_display_name(name: &str) -> Result<&str, String> {
    let name = name.trim();
    let chars = name.chars().count();
    if chars == 0 || chars > MAX_DISPLAY_NAME_CHARS {
        Err(format!(
            "a world name has 1 to {MAX_DISPLAY_NAME_CHARS} characters"
        ))
    } else if name.chars().any(is_hidden) {
        Err("a world name has no control or invisible character".to_owned())
    } else if name.chars().all(char::is_whitespace) {
        Err("a world name has a visible character".to_owned())
    } else {
        Ok(name)
    }
}

/// Control characters and the invisible ones that change how text shows: the protocol's rule
/// (`game_protocol::is_hidden`), shared so that every name a host can create, guests accept
/// when it is announced on the LAN.
fn is_hidden(c: char) -> bool {
    game_protocol::is_hidden(c)
}

/// The name to show for a world: its `world.ron` name if it is a valid display name (a
/// hand-edited one may not be), else its folder id.
pub fn display_name_or<'a>(name: &'a str, id: &'a str) -> &'a str {
    validate_display_name(name).unwrap_or(id)
}

/// The name the world `id`, in `dir`, shows: the one it was given since, else that of its `world.ron`.
fn shown_name(dir: &Path, first: &str, id: &str) -> String {
    label::read(dir).unwrap_or_else(|| display_name_or(first, id).to_owned())
}

/// The folder id a display name suggests, before any suffix: lower case ASCII letters and
/// digits kept, common Latin accents folded (`é` to `e`, `œ` to `oe`), everything else a
/// single `-`, no `-` at either end, at most [`MAX_WORLD_NAME_LEN`] − [`SUFFIX_ROOM`] bytes;
/// [`FALLBACK_ID`] when nothing is left.
pub fn slug(name: &str) -> String {
    let mut slug = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            slug.push(c);
        } else if let Some(folded) = fold_accent(c) {
            slug.push_str(folded);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let mut slug = slug.trim_matches('-').to_owned();
    slug.truncate(MAX_WORLD_NAME_LEN - SUFFIX_ROOM);
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() {
        FALLBACK_ID.to_owned()
    } else {
        slug.to_owned()
    }
}

/// A lower case accented letter's ASCII spelling, for the Latin languages the game is likely
/// to see; `None` for anything else (then replaced by `-`).
fn fold_accent(c: char) -> Option<&'static str> {
    Some(match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => "a",
        'æ' => "ae",
        'ç' => "c",
        'è' | 'é' | 'ê' | 'ë' => "e",
        'ì' | 'í' | 'î' | 'ï' => "i",
        'ñ' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => "o",
        'œ' => "oe",
        'ß' => "ss",
        'ù' | 'ú' | 'û' | 'ü' => "u",
        'ý' | 'ÿ' => "y",
        _ => return None,
    })
}

/// The folder ids tried for `slug`, in order: itself, then `slug-2` to `slug-999`, each a
/// valid world name (a Windows device name such as `con` is skipped to `con-2`).
pub fn folder_ids(slug: &str) -> impl Iterator<Item = String> + '_ {
    std::iter::once(slug.to_owned())
        .chain((2..=MAX_SUFFIX).map(move |n| format!("{slug}-{n}")))
        .filter(|id| validate_world_name(id).is_ok())
}

/// Every world of `worlds_dir`, most recently played first (then by id). A missing folder is
/// an empty list. Folders that are not worlds (no `world.ron`, a name no server could open)
/// are left out.
pub fn list(worlds_dir: &Path) -> Result<Vec<WorldEntry>, StoreError> {
    let entries = match fs::read_dir(worlds_dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(io_error("listing", worlds_dir)(e)),
    };
    let mut worlds = Vec::new();
    for entry in entries {
        let entry = entry.map_err(io_error("listing", worlds_dir))?;
        let Ok(id) = entry.file_name().into_string() else {
            continue;
        };
        let dir = entry.path();
        if validate_world_name(&id).is_err() {
            continue;
        }
        let (name, status, allow_cheats, mode, game_pack, packs) = if dir.join(WORLD_FILE).is_file()
        {
            match folder::read_meta(&dir) {
                // One world's lock that cannot be checked never hides the others.
                Ok(meta) => (
                    shown_name(&dir, &meta.name, &id),
                    match is_locked(&dir) {
                        Ok(true) => WorldStatus::Locked,
                        // Said here, before Play is pressed: opening it would be refused.
                        Ok(false) => match meta.algorithm_mismatch() {
                            Some(other) => WorldStatus::Unreadable(other.to_string()),
                            None => WorldStatus::Ready,
                        },
                        Err(error) => WorldStatus::Unreadable(error.to_string()),
                    },
                    meta.allow_cheats,
                    meta.mode,
                    Some(meta.game_pack),
                    meta.packs,
                ),
                Err(reason) => (
                    label::read(&dir).unwrap_or_else(|| id.clone()),
                    WorldStatus::Unreadable(reason),
                    false,
                    None,
                    None,
                    BTreeSet::new(),
                ),
            }
        } else if dir.join(DELETING_FILE).is_file() {
            (
                id.clone(),
                WorldStatus::PartlyDeleted,
                false,
                None,
                None,
                BTreeSet::new(),
            )
        } else {
            continue;
        };
        let last_played =
            modified(&dir.join(DATABASE_FILE)).or_else(|| modified(&dir.join(WORLD_FILE)));
        worlds.push(WorldEntry {
            id,
            name,
            last_played,
            status,
            allow_cheats,
            mode,
            game_pack,
            packs,
            cheats_used: allow_cheats && cheats_used(&dir),
            preview: preview::stamp(&dir),
        });
    }
    worlds.sort_by(|a, b| {
        b.last_played
            .cmp(&a.last_played)
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(worlds)
}

fn modified(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Whether another process holds the world (its lock is taken). The lock is tried and released
/// at once, never kept; a world without a lock file was never opened, so it is free.
fn is_locked(dir: &Path) -> Result<bool, StoreError> {
    let path = dir.join(LOCK_FILE);
    // Read only (a lock needs no write access: fewer permission refusals), never created.
    let file = match OpenOptions::new().read(true).open(&path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(io_error("opening", &path)(e)),
    };
    match file.try_lock() {
        // On the file itself (`WorldLock`'s `Drop` says why).
        Ok(()) => file
            .unlock()
            .map(|()| false)
            .map_err(io_error("unlocking", &path)),
        Err(TryLockError::WouldBlock) => Ok(true),
        Err(TryLockError::Error(e)) => Err(io_error("locking", &path)(e)),
    }
}

/// What [`create`] needs besides the name.
pub struct NewWorld<'a> {
    pub worlds_dir: &'a Path,
    /// The player's text ([`validate_display_name`]).
    pub name: &'a str,
    /// `None`: a random seed.
    pub seed: Option<u64>,
    /// Whether the world allows cheats (ADR 0031): chosen now, never changed.
    pub allow_cheats: bool,
    /// What becomes of the stacks of who dies (ADR 0091): chosen now, never changed; `None`: what the
    /// pack proposes.
    pub on_death: Option<OnDeath>,
    /// The mode its players start in (ADR 0099), by its name: chosen now, never changed; `None`: the one its packs
    /// propose.
    pub mode: Option<String>,
    pub registry: &'a BlockRegistry,
    pub pack: &'a PackWorldgen,
}

/// Creates a world: claims a free folder id derived from the name, then writes its
/// `world.ron` (display name, seed, the pack's generator settings) as a server's first start
/// would, and releases it. Returns its id. Nothing is left behind when it fails.
pub fn create(world: &NewWorld<'_>) -> Result<String, StoreError> {
    let name = validate_display_name(world.name).map_err(StoreError::InvalidName)?;
    let seed = match world.seed {
        Some(seed) => seed,
        None => random_seed()?,
    };
    // Before a folder is claimed: a refusal of the world to make never needs one removed, and a
    // `Refused` below can only come from a world another process made there.
    folder::land_of_a_new_world(seed, world.registry, world.pack)?;
    fs::create_dir_all(world.worlds_dir).map_err(io_error("creating", world.worlds_dir))?;
    let slug = slug(name);
    for id in folder_ids(&slug) {
        let dir = world.worlds_dir.join(&id);
        // `create_dir` fails when the folder exists: claiming it is atomic.
        match fs::create_dir(&dir) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(io_error("creating", &dir)(e)),
        }
        failpoints::point(CLAIMED);
        let created = folder::open_or_create(&WorldRequest {
            worlds_dir: world.worlds_dir,
            name: &id,
            display_name: Some(name),
            existing_only: false,
            seed: &Sourced::new(seed, ConfigOrigin::Default),
            allow_cheats: &Sourced::new(world.allow_cheats, ConfigOrigin::Default),
            on_death: &Sourced::new(world.on_death, ConfigOrigin::Default),
            mode: &Sourced::new(world.mode.clone(), ConfigOrigin::Default),
            pack: world.pack,
            registry: world.registry,
            now_utc: folder::utc_now(),
        });
        return match created {
            // Dropping it releases the lock: the world is written, not opened.
            Ok(opened) if opened.created => Ok(id),
            // A `world.ron` appeared since the claim (another process made this world): not
            // ours, nothing removed, the next id.
            Ok(_) => continue,
            // Another process made or holds it since the claim: nothing removed.
            Err(
                error @ (WorldFolderError::Locked { .. }
                | WorldFolderError::NotAWorld { .. }
                | WorldFolderError::Refused { .. }
                | WorldFolderError::Unreadable(_)),
            ) => Err(error.into()),
            Err(error) => {
                // Only what this call made, by name, and the folder if it is then empty.
                for file in [WORLD_FILE, folder::TEMP_FILE, LOCK_FILE] {
                    let path = dir.join(file);
                    let _ = retry_refused(|| fs::remove_file(&path));
                }
                let _ = retry_refused(|| fs::remove_dir(&dir));
                Err(error.into())
            }
        };
    }
    Err(StoreError::NoFreeId(slug))
}

/// A seed from the operating system's random source (the netcode key generator's).
fn random_seed() -> Result<u64, StoreError> {
    let bytes =
        lightyear::netcode::try_generate_key().map_err(|e| StoreError::Random(format!("{e:?}")))?;
    let mut seed = [0; 8];
    seed.copy_from_slice(&bytes[..8]);
    Ok(u64::from_le_bytes(seed))
}

/// Deletes the world `id` of `worlds_dir`, its whole folder: refused for a name no server could
/// open (never a path outside the folder), a folder that is a link (never what it points to),
/// a folder holding neither `world.ron` nor [`DELETING_FILE`] (never a folder that is not a
/// world) and a world another process holds. Under the lock, `world.ron` is first renamed to
/// [`DELETING_FILE`]; then everything else goes (links inside are removed, never followed),
/// the marker, the lock file and the folder. A file another program holds is tried again for
/// about a second ([`retry_refused`]); one still in use then stops it with the marker left:
/// the world lists as [`WorldStatus::PartlyDeleted`] and opens nowhere.
pub fn delete(worlds_dir: &Path, id: &str) -> Result<(), StoreError> {
    let dir = world_folder(worlds_dir, id)?;
    let world_file = dir.join(WORLD_FILE);
    let marker = dir.join(DELETING_FILE);
    if !world_file.is_file() && !marker.is_file() {
        return Err(StoreError::NotFound(id.to_owned()));
    }
    let lock = folder::lock(&dir, id)?;
    if world_file.is_file() {
        retry_refused(|| fs::rename(&world_file, &marker))
            .map_err(io_error("marking for deletion", &world_file))?;
    }
    failpoints::point(MARKED);
    empty(&dir, DELETING_FILE, lock)
}

/// The folder of the world `id` of `worlds_dir`: a folder of a name a world may have (never a path outside `worlds_dir`),
/// and no link (never what it points to). What it holds is not looked at.
pub fn world_folder(worlds_dir: &Path, id: &str) -> Result<PathBuf, StoreError> {
    validate_world_name(id).map_err(StoreError::InvalidName)?;
    let dir = worlds_dir.join(id);
    match fs::symlink_metadata(&dir) {
        Ok(meta) if meta.file_type().is_symlink() => Err(StoreError::Link(id.to_owned())),
        Ok(meta) if meta.is_dir() => Ok(dir),
        Ok(_) => Err(StoreError::NotFound(id.to_owned())),
        Err(e) if e.kind() == ErrorKind::NotFound => Err(StoreError::NotFound(id.to_owned())),
        Err(e) => Err(io_error("reading", &dir)(e)),
    }
}

/// Gives the world `id` of `worlds_dir` the name `name` to show ([`validate_display_name`]). Refused for a world another
/// process holds. Its folder and its `world.ron` stay as they are.
pub fn rename(worlds_dir: &Path, id: &str, name: &str) -> Result<(), StoreError> {
    let name = validate_display_name(name).map_err(StoreError::InvalidName)?;
    let dir = world_folder(worlds_dir, id)?;
    if !dir.join(WORLD_FILE).is_file() {
        return Err(StoreError::NotFound(id.to_owned()));
    }
    let _held = folder::lock(&dir, id)?;
    Ok(label::write(&dir, name)?)
}

/// Removes the folder `dir`, which `lock` holds and which is no world any more: everything in it, then `marker`, which says so
/// until then, the lock file and the folder. Links inside are removed, never followed.
fn empty(dir: &Path, marker: &str, lock: WorldLock) -> Result<(), StoreError> {
    let entries = fs::read_dir(dir).map_err(io_error("listing", dir))?;
    for entry in entries {
        let entry = entry.map_err(io_error("listing", dir))?;
        let name = entry.file_name();
        if name == LOCK_FILE || name == marker {
            continue;
        }
        let path = entry.path();
        let kind = entry.file_type().map_err(io_error("reading", &path))?;
        retry_refused(|| {
            if kind.is_symlink() {
                // The link only (a link to a folder is a directory entry on Windows).
                fs::remove_file(&path).or_else(|_| fs::remove_dir(&path))
            } else if kind.is_dir() {
                fs::remove_dir_all(&path)
            } else {
                fs::remove_file(&path)
            }
        })
        .map_err(io_error("deleting", &path))?;
        failpoints::point(ENTRY_REMOVED);
    }
    let marker = dir.join(marker);
    match retry_refused(|| fs::remove_file(&marker)) {
        Err(e) if e.kind() != ErrorKind::NotFound => return Err(io_error("deleting", &marker)(e)),
        _ => {}
    }
    failpoints::point(MARKER_REMOVED);
    drop(lock);
    let lock_path = dir.join(LOCK_FILE);
    retry_refused(|| fs::remove_file(&lock_path)).map_err(io_error("deleting", &lock_path))?;
    failpoints::point(LOCK_REMOVED);
    retry_refused(|| fs::remove_dir(dir)).map_err(io_error("deleting", dir))
}

/// Whether `dir`'s database records a cheat used ([`game_persistence::peek_meta`]): a read-only
/// look that never creates nor changes a file. An unreadable database reads as no.
fn cheats_used(dir: &Path) -> bool {
    game_persistence::peek_meta(&dir.join(DATABASE_FILE), MetaKey::CheatsUsed)
        .is_ok_and(|value| value.is_some())
}
