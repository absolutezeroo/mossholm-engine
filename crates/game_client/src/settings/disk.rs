//! The disk and process side of the client settings: where `client.ron` is, reading it,
//! writing it back (atomically, a faulty one kept as `.faulty`), and the process environment.
//! Start-up only, never in the tick; in game the file is written by `store.rs` through the
//! same atomic write ([`write_file_atomically`]), off the main thread. A faulty file is told on
//! the title ([`notice`]).
//!
//! Location: `dirs::config_dir()` + `voxel-mmo/client.ron` (Windows
//! `%APPDATA%\voxel-mmo\client.ron`, Linux `$XDG_CONFIG_HOME` or `~/.config/voxel-mmo/`, macOS
//! `~/Library/Application Support/voxel-mmo/`). `dirs` 7.0.0 was chosen over `directories`
//! 6.0.0 (same author and backend, adds a qualifier/organisation naming scheme and a `config`
//! subfolder on Windows that we do not need) and `etcetera` 0.11.0 (lighter, but its default
//! strategy picks the XDG layout on macOS, meant for command-line tools): one function, native
//! folders on the three systems, the most used of the three (checked on crates.io on
//! 2026-12-09, all MIT OR Apache-2.0; `dirs-sys` pulls `option-ext`, MPL-2.0, allowed).

use std::env::VarError;
use std::ffi::OsString;
use std::fs;
use std::io::{ErrorKind, Write as _};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use bevy::log::{debug, info, warn};
use game_content::config::{ConfigErrors, EnvLookup, env_override};

use super::store::StoreInfo;
use super::{ClientSettings, PathValue, Reset, Sources, env};
use crate::content::default_content_dirs;

/// Name of the settings file.
pub const FILE_NAME: &str = "client.ron";
/// Folder of the game in the user config folder.
const APP_DIR: &str = "voxel-mmo";
/// Added to the name of a faulty file, kept for the player to correct. Not `.bak`, which a later
/// session's first change replaces.
const FAULTY_SUFFIX: &str = ".faulty";
/// Settings named by the title's notice; the log has them all.
const MAX_RESET_NAMED: usize = 5;

/// The process environment for [`EnvLookup`]. A set but non-Unicode variable reads as "":
/// every client variable refuses it with an error naming it (a path variable through
/// `PathValue`, the others because "" does not parse), never a silent fallback to a default
/// or the path "".
pub fn process_env(name: &str) -> Option<String> {
    match std::env::var(name) {
        Err(VarError::NotPresent) => None,
        value => Some(value.unwrap_or_default()),
    }
}

/// The player's data folder, `dirs::data_dir()` + `voxel-mmo` (Windows `%APPDATA%\voxel-mmo`):
/// the `game` binary keeps the single-player worlds in its `worlds` folder (step M0-6).
/// `None` without a home folder.
pub fn data_dir() -> Option<PathBuf> {
    dirs::data_dir().map(|dir| dir.join(APP_DIR))
}

/// Where `client.ron` is: `VOXEL_CLIENT_CONFIG` if set (an empty value is an error), else the
/// user config folder, else (no home folder) the working directory, with a warning.
pub fn settings_path(lookup: EnvLookup<'_>) -> Result<(PathBuf, Option<String>), ConfigErrors> {
    let mut errors = ConfigErrors::default();
    let named = env_override::<PathValue>(lookup, "client_config", env::CLIENT_CONFIG, &mut errors);
    if let Some(path) = named {
        return Ok((path.value.0, None));
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(match dirs::config_dir() {
        Some(dir) => (dir.join(APP_DIR).join(FILE_NAME), None),
        None => (
            PathBuf::from(FILE_NAME),
            Some(format!(
                "no user config folder (no home folder?): using {FILE_NAME} in the working \
                 directory"
            )),
        ),
    })
}

/// What to log about the settings once logging is up (the settings are read before the
/// window, and Bevy's `LogPlugin` starts with the app).
#[derive(Debug)]
pub struct SettingsReport {
    pub path: PathBuf,
    /// The effective top-level settings and the section values the file set
    /// (`ClientSettings`'s `Display`).
    pub summary: String,
    /// Logged at `debug` level only (no IP address in `info` logs, INV-13).
    pub connect_addr: SocketAddr,
    pub notes: Vec<String>,
    pub warnings: Vec<String>,
}

impl SettingsReport {
    pub fn log(&self) {
        info!(
            "client settings from {}:\n{}",
            self.path.display(),
            self.summary
        );
        debug!(connect_addr = %self.connect_addr, "client settings");
        for note in &self.notes {
            info!("{note}");
        }
        for warning in &self.warnings {
            warn!("{warning}");
        }
    }
}

/// The settings and their report.
#[derive(Debug)]
pub struct LoadedClientSettings {
    pub settings: ClientSettings,
    pub report: SettingsReport,
}

/// The standalone network client (`game_client` binary). Without a content folder it stops here,
/// naming every folder looked at (the `game` binary's is its server's, checked there).
pub fn load_standalone(lookup: EnvLookup<'_>) -> anyhow::Result<LoadedClientSettings> {
    let loaded = load(lookup)?;
    default_content_dirs().check(&loaded.settings.content_dir, Path::is_dir)?;
    Ok(loaded)
}

/// The `game` binary (single player): the same file, without the connection variables
/// (`VOXEL_CONNECT_ADDR`, its deprecated alias and `VOXEL_CLIENT_ID`): the integrated server
/// is joined in memory, so they mean nothing there and an invalid one must not stop it.
pub fn load_integrated(lookup: EnvLookup<'_>) -> anyhow::Result<LoadedClientSettings> {
    let filtered = |name: &str| {
        if [env::CONNECT_ADDR, env::SERVER_ADDR, env::CLIENT_ID].contains(&name) {
            None
        } else {
            lookup(name)
        }
    };
    load(&filtered)
}

fn load(lookup: EnvLookup<'_>) -> anyhow::Result<LoadedClientSettings> {
    let (path, location_warning) = match settings_path(lookup) {
        Ok(found) => found,
        Err(mut errors) => {
            // Every environment error at once: the other variables too.
            if let Err(more) = ClientSettings::from_env(lookup) {
                for error in more.as_slice() {
                    errors.push(error.clone());
                }
            }
            return Err(errors.into());
        }
    };
    let mut warnings: Vec<String> = location_warning.into_iter().collect();
    let mut notes = Vec::new();
    let shown = path.display().to_string();
    let mut unreadable = None;
    // `writable`: an unreadable path (permissions, a folder) is never replaced.
    let (text, mut writable) = match fs::read_to_string(&path) {
        Ok(text) => (Some(text), true),
        Err(e) if e.kind() == ErrorKind::NotFound => (None, true),
        Err(e) => {
            warnings.push(format!(
                "cannot read {shown}: {e}; every client setting is at its default (the file \
                 is left unchanged)"
            ));
            unreadable = Some(Reset::Everything(e.to_string()));
            (None, false)
        }
    };
    let loaded = ClientSettings::load(&Sources {
        file: text.as_deref().map(|text| (shown.as_str(), text)),
        env: lookup,
    })?;
    warnings.extend(loaded.warnings);
    // A read-only file is the player's choice: respected, with one warning when it would
    // have been corrected.
    let read_only = text.is_some()
        && fs::metadata(&path).is_ok_and(|metadata| metadata.permissions().readonly());
    if read_only && loaded.rewrite.is_some() {
        warnings.push(format!(
            "{shown} is read-only: the corrected settings are used but not saved"
        ));
        writable = false;
    }
    // What the game may write in game (ADR 0048): never an unreadable path, a read-only file
    // nor a newer game's file.
    let not_writable = if read_only {
        Some(format!("{shown} is read-only"))
    } else if !writable {
        Some(format!("{shown} cannot be read"))
    } else if loaded.settings.newer_file {
        Some(format!("{shown} was written by a newer game"))
    } else {
        None
    };
    let mut exists = text.is_some();
    let mut repaired = false;
    if let Some(new_text) = loaded.rewrite.filter(|_| writable) {
        match replace(&path, text.as_deref(), &new_text) {
            Ok(()) if text.is_some() => {
                repaired = true;
                warnings.push(format!(
                    "{shown}: rewritten with the corrected settings (the previous file is kept \
                     as {shown}{FAULTY_SUFFIX})"
                ));
            }
            Ok(()) => {
                exists = true;
                notes.push(format!(
                    "{shown} not found: wrote the default settings there"
                ));
            }
            Err(e) => warnings.push(format!("{e:#}; the settings are used but not saved")),
        }
    }
    let mut settings = loaded.settings;
    settings.notice = notice(&path, &unreadable.unwrap_or(loaded.reset), repaired);
    settings.store = Some(StoreInfo {
        path: path.clone(),
        read_only: not_writable,
        exists,
        repaired,
    });
    let loaded_settings = settings;
    Ok(LoadedClientSettings {
        report: SettingsReport {
            path,
            summary: loaded_settings.to_string(),
            connect_addr: loaded_settings.connect_addr.value,
            notes,
            warnings,
        },
        settings: loaded_settings,
    })
}

/// What the title tells of the file at `path`, whose mistakes cost `reset`; `kept`: it was
/// replaced, and the player's own is beside it.
fn notice(path: &Path, reset: &Reset, kept: bool) -> Option<String> {
    let name = path.file_name().unwrap_or(path.as_os_str());
    let name = name.to_string_lossy();
    let cost = match reset {
        Reset::Nothing => return None,
        Reset::Everything(why) => {
            format!("Your settings are back to their default: {name} cannot be read ({why}).")
        }
        Reset::Values(settings) => {
            let named = settings
                .iter()
                .take(MAX_RESET_NAMED)
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(", ");
            let more = match settings.len().saturating_sub(MAX_RESET_NAMED) {
                0 => String::new(),
                more => format!(" and {more} more"),
            };
            format!(
                "Some settings of {name} are not valid and are back to their default: \
                 {named}{more}."
            )
        }
    };
    let file = if kept {
        format!(
            "Your file is kept beside it as {name}{FAULTY_SUFFIX}: correct it, then give it its \
             name back."
        )
    } else {
        "The file is left as it is.".to_owned()
    };
    Some(format!("{cost} {file}"))
}

/// Writes `text` to `path`; `faulty`, what the player's file held, is kept beside it first. As it
/// was read, not copied: another game starting may have replaced the file since.
fn replace(path: &Path, faulty: Option<&str>, text: &str) -> anyhow::Result<()> {
    if let Some(faulty) = faulty {
        let kept = with_suffix(path, FAULTY_SUFFIX);
        write_file_atomically(&kept, faulty, false)
            .with_context(|| format!("writing {}", kept.display()))?;
    }
    write_file_atomically(path, text, false).with_context(|| format!("writing {}", path.display()))
}

/// Writes `text` to `path` through a temporary file in the same folder, renamed over it (a
/// crash never leaves half a file); with `backup`, the current file is first copied to
/// `<path>.bak`. Creates the folder. The system's error as it is: its kind tells a "permission
/// denied" worth trying again (`writer.rs`).
pub(super) fn write_file_atomically(path: &Path, text: &str, backup: bool) -> std::io::Result<()> {
    if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        fs::create_dir_all(dir)?;
    }
    if backup {
        match fs::copy(path, with_suffix(path, ".bak")) {
            // The player deleted the file since: nothing to keep, and the write goes on.
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            copied => {
                copied?;
            }
        }
    }
    // The process id: two clients starting at once never share a temporary file.
    let tmp = with_suffix(path, &format!(".{}.tmp", std::process::id()));
    let written = fs::File::create(&tmp)
        .and_then(|mut file| {
            file.write_all(text.as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&tmp, path));
    if written.is_err() {
        // Best effort: the temporary file is useless now.
        let _ = fs::remove_file(&tmp);
    }
    written
}

/// `path` with `suffix` appended to its file name (`client.ron` -> `client.ron.bak`).
fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(path.as_os_str());
    name.push(suffix);
    PathBuf::from(name)
}
