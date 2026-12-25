//! The player's folders, `mossholm` in the user's data and config folders, and taking over what an
//! older game left in `voxel-mmo`, their name until 2026-12-25.
//!
//! [`take_over_old_folders`] runs once, first thing in `main`: it copies the old folder beside the
//! new one's place, then gives the copy its name in one rename. A game stopped half way leaves no
//! new folder, only a partial copy the next start replaces. The old folder is never changed but for
//! two empty lock files. While the new folder does not exist the old one is still the player's
//! ([`in_folder`]), so whatever stops the copy (a full disk, a world open in another game) costs
//! nothing: the game plays from the old folder and tries again at its next start.
//!
//! What a game plays in the old folder once it was copied would be lost to the player, so two locks
//! keep the copy and the play apart. [`COPY_LOCK`] is held while copying: a game started meanwhile
//! waits, then finds the new folder. [`PLAYED_LOCK`] is shared by the games that play from the old
//! folder, until they end ([`TakenOver`] holds it): no other one copies it under them.
//!
//! Start-up only, never in the tick. It blocks, before any window: large worlds take some seconds,
//! once.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Context as _;
use bevy::log::{info, warn};

use super::writer::is_held;

/// The game's folder in the user's data and config folders.
const APP_DIR: &str = "mossholm";
/// Its name before 2026-12-25.
const OLD_APP_DIR: &str = "voxel-mmo";
/// The copy while it is not whole.
const PARTIAL_DIR: &str = "mossholm.partial";
/// In the old folder: held by the one game that copies it, or that looks whether it can.
const COPY_LOCK: &str = "taken-over.lock";
/// In the old folder: shared by every game that plays from it.
const PLAYED_LOCK: &str = "played.lock";
/// How often the finished copy is given its name while another program (an antivirus, an indexer)
/// has one of its files open, which Windows then refuses, and how long between two tries.
const RENAME_ATTEMPTS: u32 = 20;
const RENAME_WAIT: Duration = Duration::from_millis(100);
/// The single-player worlds, in the data folder.
const WORLDS_DIR: &str = "worlds";
/// Held in each world's folder by the game that has it open (`game_server::world`), and made again
/// by the next one that opens it.
const WORLD_LOCK: &str = "world.lock";

/// The player's data folder, `dirs::data_dir()` + `mossholm` (Windows `%APPDATA%\mossholm`): the
/// `game` binary keeps the single-player worlds in its `worlds` folder (step M0-6). `None` without
/// a home folder.
pub fn data_dir() -> Option<PathBuf> {
    dirs::data_dir().map(|dir| in_folder(&dir))
}

/// The folder of `client.ron`; `None` without a home folder.
pub(super) fn config_dir() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| in_folder(&dir))
}

/// The game's folder in `parent`: the old one while it alone is there.
fn in_folder(parent: &Path) -> PathBuf {
    let folder = parent.join(APP_DIR);
    let old = parent.join(OLD_APP_DIR);
    if !folder.exists() && old.is_dir() {
        old
    } else {
        folder
    }
}

/// What [`take_over_old_folders`] did, to log once logging is up and to keep until the game ends.
#[derive(Debug, Default)]
#[must_use = "logged once the app is built, and kept until the game ends"]
pub struct TakenOver {
    notes: Vec<String>,
    warnings: Vec<String>,
    /// The [`PLAYED_LOCK`]s of the old folders this game plays from.
    played: Held,
}

impl TakenOver {
    pub fn log(&self) {
        for note in &self.notes {
            info!("{note}");
        }
        for warning in &self.warnings {
            warn!("{warning}");
        }
    }
}

/// Copies the folders an older game left to their new name, if that was not done yet. To call
/// before anything asks for [`data_dir`] or the settings.
pub fn take_over_old_folders() -> TakenOver {
    let mut parents: Vec<PathBuf> = [dirs::data_dir(), dirs::config_dir()]
        .into_iter()
        .flatten()
        .collect();
    // One and the same on Windows and macOS.
    parents.dedup();
    take_over_in(&parents)
}

fn take_over_in(parents: &[PathBuf]) -> TakenOver {
    let mut done = TakenOver::default();
    for parent in parents {
        let old = parent.join(OLD_APP_DIR);
        let folder = parent.join(APP_DIR);
        match take_over(parent, &mut done.played) {
            Ok(false) => {}
            Ok(true) => done.notes.push(format!(
                "copied {} to {}, the game's folder from now on; the old one is no longer used \
                 and may be deleted",
                old.display(),
                folder.display()
            )),
            Err(error) => done.warnings.push(format!(
                "{} is still the game's folder, it could not be copied to {} (tried again at the \
                 next start): {error:#}",
                old.display(),
                folder.display()
            )),
        }
    }
    done
}

/// Whether the old folder of `parent` was copied. An error leaves no new folder: this game plays
/// from the old one, and `played` holds its [`PLAYED_LOCK`].
fn take_over(parent: &Path, played: &mut Held) -> anyhow::Result<bool> {
    let old = parent.join(OLD_APP_DIR);
    let folder = parent.join(APP_DIR);
    if folder.exists() || !old.is_dir() {
        return Ok(false);
    }
    // Waits for a game that is copying: it frees the lock once it is done, or stopped.
    let mut looking = Held::default();
    let copy_lock = lock_file(&old.join(COPY_LOCK))?;
    copy_lock.lock().context("locking the old folder")?;
    looking.0.push(copy_lock);
    if folder.exists() {
        return Ok(false);
    }
    let copied = copy_over(parent, &old, &folder);
    if copied.is_err() {
        // Before the copy lock goes: another game would copy the folder in between.
        let play_lock = lock_file(&old.join(PLAYED_LOCK))?;
        play_lock
            .lock_shared()
            .context("locking the old folder, played from")?;
        played.0.push(play_lock);
    }
    copied.map(|()| true)
}

/// Copies `old` to `folder`, under the [`COPY_LOCK`].
fn copy_over(parent: &Path, old: &Path, folder: &Path) -> anyhow::Result<()> {
    let mut held = Held::default();
    held.lock(
        lock_file(&old.join(PLAYED_LOCK))?,
        "another game plays from it",
    )?;
    hold_worlds(&old.join(WORLDS_DIR), &mut held)?;
    // Before the first byte: worlds are large, and this would be found again at every start.
    refuse_links(old)?;

    let partial = parent.join(PARTIAL_DIR);
    match fs::remove_dir_all(&partial) {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            return Err(error).with_context(|| format!("deleting {}", partial.display()));
        }
        _ => {}
    }
    let copied = copy_folder(old, &partial).and_then(|()| {
        rename_with_retries(&partial, folder, &|from, to| fs::rename(from, to))
            .with_context(|| format!("naming {}", folder.display()))
    });
    if copied.is_err() {
        // Best effort: a full disk gets its room back, and the next start deletes the rest.
        let _ = fs::remove_dir_all(&partial);
    }
    copied
}

/// One rename, tried again while another program has a file of the folder open.
fn rename_with_retries(
    from: &Path,
    to: &Path,
    rename: &dyn Fn(&Path, &Path) -> io::Result<()>,
) -> io::Result<()> {
    let mut attempt = 1;
    loop {
        match rename(from, to) {
            Err(error) if is_held(&error) && attempt < RENAME_ATTEMPTS => {
                attempt += 1;
                std::thread::sleep(RENAME_WAIT);
            }
            result => return result,
        }
    }
}

/// Opens a lock file of the old folder, made when it is not there.
fn lock_file(path: &Path) -> anyhow::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .with_context(|| format!("opening {}", path.display()))
}

/// Locked files, released on the files themselves (`game_server`'s `WorldLock` says why).
#[derive(Debug, Default)]
struct Held(Vec<File>);

impl Held {
    fn lock(&mut self, file: File, held_by_another: &str) -> anyhow::Result<()> {
        match file.try_lock() {
            Ok(()) => self.0.push(file),
            Err(TryLockError::WouldBlock) => anyhow::bail!("{held_by_another}"),
            Err(TryLockError::Error(error)) => return Err(error).context("locking a file"),
        }
        Ok(())
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        for file in &self.0 {
            // Closing the file releases it too.
            let _ = file.unlock();
        }
    }
}

/// Locks every world of `worlds`: the database of an open one changes under the copy.
fn hold_worlds(worlds: &Path, held: &mut Held) -> anyhow::Result<()> {
    let entries = match fs::read_dir(worlds) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        entries => entries.with_context(|| format!("reading {}", worlds.display()))?,
    };
    for entry in entries {
        let world = entry
            .with_context(|| format!("reading {}", worlds.display()))?
            .path();
        let lock = world.join(WORLD_LOCK);
        match File::open(&lock) {
            Ok(file) => held.lock(
                file,
                &format!("the world {} is open in another game", world.display()),
            )?,
            // A file beside the worlds, or a world never opened.
            Err(error)
                if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {}
            Err(error) => {
                return Err(error).with_context(|| format!("opening {}", lock.display()));
            }
        }
    }
    Ok(())
}

/// Refuses a folder that holds a link: what it leads to may be anywhere, the folder itself
/// included.
fn refuse_links(folder: &Path) -> anyhow::Result<()> {
    let entries = fs::read_dir(folder).with_context(|| format!("reading {}", folder.display()))?;
    for entry in entries {
        let entry = entry.with_context(|| format!("reading {}", folder.display()))?;
        let path = entry.path();
        let kind = entry
            .file_type()
            .with_context(|| format!("reading {}", path.display()))?;
        if kind.is_dir() {
            refuse_links(&path)?;
        } else if !kind.is_file() {
            return Err(is_a_link(&path));
        }
    }
    Ok(())
}

fn is_a_link(path: &Path) -> anyhow::Error {
    anyhow::anyhow!("{} is a link: move the folder by hand", path.display())
}

/// Copies `from` into `to`, which does not exist. The lock files are left out: this process holds
/// them, and Windows then refuses to read them.
fn copy_folder(from: &Path, to: &Path) -> anyhow::Result<()> {
    fs::create_dir(to).with_context(|| format!("creating {}", to.display()))?;
    let entries = fs::read_dir(from).with_context(|| format!("reading {}", from.display()))?;
    for entry in entries {
        let entry = entry.with_context(|| format!("reading {}", from.display()))?;
        let name = entry.file_name();
        if name == COPY_LOCK || name == PLAYED_LOCK || name == WORLD_LOCK {
            continue;
        }
        let source = entry.path();
        let kind = entry
            .file_type()
            .with_context(|| format!("reading {}", source.display()))?;
        if kind.is_dir() {
            copy_folder(&source, &to.join(name))?;
        } else if kind.is_file() {
            copy_file(&source, &to.join(name))
                .with_context(|| format!("copying {}", source.display()))?;
        } else {
            // Made since `refuse_links` looked.
            return Err(is_a_link(&source));
        }
    }
    Ok(())
}

/// A copy on the disk before the folder gets its name, dated as the original (the list of worlds
/// shows when each was last played).
fn copy_file(from: &Path, to: &Path) -> io::Result<()> {
    let mut source = File::open(from)?;
    let metadata = source.metadata()?;
    let mut copy = File::create_new(to)?;
    io::copy(&mut source, &mut copy)?;
    if let Ok(modified) = metadata.modified() {
        copy.set_modified(modified)?;
    }
    copy.sync_all()?;
    // Last: a read-only `client.ron` is the player's choice, and is respected.
    fs::set_permissions(to, metadata.permissions())
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use super::*;

    /// A user folder where an older game left a world and its settings.
    fn with_old_folder(name: &str) -> PathBuf {
        let parent = crate::settings::tests::temp_dir(name);
        let world = parent.join(OLD_APP_DIR).join(WORLDS_DIR).join("home");
        fs::create_dir_all(&world).unwrap();
        fs::write(world.join("world.sqlite"), "blocks").unwrap();
        fs::write(world.join(WORLD_LOCK), "").unwrap();
        fs::write(parent.join(OLD_APP_DIR).join("client.ron"), "(fov: 90)").unwrap();
        parent
    }

    fn database(folder: &Path) -> PathBuf {
        folder.join(WORLDS_DIR).join("home").join("world.sqlite")
    }

    fn take_over_one(parent: &Path) -> TakenOver {
        take_over_in(&[parent.to_owned()])
    }

    #[test]
    fn worlds_and_settings_are_copied_once_and_the_old_folder_stays() {
        let parent = with_old_folder("take_over");
        let (old, folder) = (parent.join(OLD_APP_DIR), parent.join(APP_DIR));
        let played = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let file = OpenOptions::new().write(true).open(database(&old)).unwrap();
        file.set_modified(played).unwrap();
        drop(file);

        let done = take_over_one(&parent);
        assert!(done.warnings.is_empty(), "{:?}", done.warnings);
        assert_eq!(done.notes.len(), 1, "{:?}", done.notes);
        assert_eq!(in_folder(&parent), folder);
        assert_eq!(fs::read_to_string(database(&folder)).unwrap(), "blocks");
        assert_eq!(
            fs::read_to_string(folder.join("client.ron")).unwrap(),
            "(fov: 90)"
        );
        let modified = |path: &Path| fs::metadata(path).unwrap().modified().unwrap();
        assert_eq!(modified(&database(&folder)), played);
        assert_eq!(fs::read_to_string(database(&old)).unwrap(), "blocks");
        assert!(!parent.join(PARTIAL_DIR).exists());

        // The next start never puts the old world back over the one played since.
        fs::write(database(&folder), "more blocks").unwrap();
        let again = take_over_one(&parent);
        assert!(again.notes.is_empty() && again.warnings.is_empty());
        assert_eq!(
            fs::read_to_string(database(&folder)).unwrap(),
            "more blocks"
        );
        fs::remove_dir_all(&parent).unwrap();
    }

    #[test]
    fn a_player_without_an_old_folder_gets_the_new_name_and_nothing_is_made() {
        let parent = crate::settings::tests::temp_dir("take_over_nothing");
        fs::create_dir_all(&parent).unwrap();
        let done = take_over_one(&parent);
        assert!(done.notes.is_empty() && done.warnings.is_empty());
        assert_eq!(in_folder(&parent), parent.join(APP_DIR));
        assert_eq!(fs::read_dir(&parent).unwrap().count(), 0);
        fs::remove_dir_all(&parent).unwrap();
    }

    #[test]
    fn a_world_open_in_another_game_keeps_the_old_folder_until_it_is_closed() {
        let parent = with_old_folder("take_over_open");
        let old = parent.join(OLD_APP_DIR);
        // Another open file holds it, as another game does.
        let other = File::open(old.join(WORLDS_DIR).join("home").join(WORLD_LOCK)).unwrap();
        other.try_lock().unwrap();

        let done = take_over_one(&parent);
        assert!(done.notes.is_empty(), "{:?}", done.notes);
        assert!(
            done.warnings[0].contains("is open in another game"),
            "{:?}",
            done.warnings
        );
        assert_eq!(in_folder(&parent), old);
        assert!(!parent.join(APP_DIR).exists());

        // The next start: this game has ended, the other one closed its world.
        drop(done);
        other.unlock().unwrap();
        assert_eq!(take_over_one(&parent).notes.len(), 1);
        assert_eq!(in_folder(&parent), parent.join(APP_DIR));
        fs::remove_dir_all(&parent).unwrap();
    }

    /// Failed before: the second game copied the folder, and what the first one played there next
    /// was no longer seen by any later start.
    #[test]
    fn the_old_folder_is_not_copied_while_a_game_plays_from_it() {
        let parent = with_old_folder("take_over_played");
        let old = parent.join(OLD_APP_DIR);
        let other = File::open(old.join(WORLDS_DIR).join("home").join(WORLD_LOCK)).unwrap();
        other.try_lock().unwrap();
        let playing = take_over_one(&parent);
        assert_eq!(playing.warnings.len(), 1);
        // The world that stopped the copy is closed; the game that fell back is at its title.
        other.unlock().unwrap();

        // Two more: they share the old folder with it.
        let second = take_over_one(&parent);
        assert!(
            second.warnings[0].contains("another game plays from it"),
            "{:?}",
            second.warnings
        );
        let third = take_over_one(&parent);
        assert_eq!(third.warnings.len(), 1);
        assert_eq!(in_folder(&parent), old);

        // Played by the first one, then every game ends.
        fs::write(database(&old), "more blocks").unwrap();
        drop((playing, second, third));
        assert_eq!(take_over_one(&parent).notes.len(), 1);
        assert_eq!(
            fs::read_to_string(database(&parent.join(APP_DIR))).unwrap(),
            "more blocks"
        );
        fs::remove_dir_all(&parent).unwrap();
    }

    /// Failed before: a second start during the copy played from the old folder.
    #[test]
    fn a_game_started_during_the_copy_waits_for_it() {
        let parent = with_old_folder("take_over_twice");
        // The first game is copying.
        let copying = lock_file(&parent.join(OLD_APP_DIR).join(COPY_LOCK)).unwrap();
        copying.lock().unwrap();
        let (started, second_started) = std::sync::mpsc::channel();
        let second = std::thread::spawn({
            let parent = parent.clone();
            move || {
                started.send(()).unwrap();
                take_over_one(&parent)
            }
        });
        second_started.recv().unwrap();
        // It is done.
        fs::create_dir(parent.join(APP_DIR)).unwrap();
        copying.unlock().unwrap();

        let done = second.join().unwrap();
        assert!(done.notes.is_empty() && done.warnings.is_empty());
        assert_eq!(in_folder(&parent), parent.join(APP_DIR));
        fs::remove_dir_all(&parent).unwrap();
    }

    #[test]
    fn a_copy_another_program_reads_gets_its_name_once_it_is_done() {
        let tries = std::cell::Cell::new(0);
        let held_until = |last: u32| {
            tries.set(0);
            rename_with_retries(Path::new("from"), Path::new("to"), &|_, _| {
                tries.set(tries.get() + 1);
                if tries.get() < last {
                    Err(ErrorKind::PermissionDenied.into())
                } else {
                    Ok(())
                }
            })
        };
        held_until(3).unwrap();
        assert_eq!(tries.get(), 3);
        held_until(u32::MAX).unwrap_err();
        assert_eq!(tries.get(), RENAME_ATTEMPTS);
    }

    #[test]
    fn a_copy_stopped_half_way_is_made_again_from_the_old_folder() {
        let parent = with_old_folder("take_over_half");
        let partial = parent.join(PARTIAL_DIR);
        fs::create_dir_all(database(&partial).parent().unwrap()).unwrap();
        fs::write(database(&partial), "blo").unwrap();
        // Until then the old folder is the player's.
        assert_eq!(in_folder(&parent), parent.join(OLD_APP_DIR));

        assert_eq!(take_over_one(&parent).notes.len(), 1);
        assert_eq!(
            fs::read_to_string(database(&parent.join(APP_DIR))).unwrap(),
            "blocks"
        );
        assert!(!partial.exists());
        fs::remove_dir_all(&parent).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_never_followed_and_leaves_the_old_folder_in_use() {
        let parent = with_old_folder("take_over_link");
        let old = parent.join(OLD_APP_DIR);
        std::os::unix::fs::symlink(&old, old.join("loop")).unwrap();
        // What a copy would first delete: still there, nothing was copied before the refusal.
        fs::create_dir(parent.join(PARTIAL_DIR)).unwrap();
        let done = take_over_one(&parent);
        assert!(
            done.warnings[0].contains("is a link"),
            "{:?}",
            done.warnings
        );
        assert_eq!(in_folder(&parent), old);
        assert!(parent.join(PARTIAL_DIR).exists());
        fs::remove_dir_all(&parent).unwrap();
    }
}
