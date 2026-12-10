//! The disk and process side of the client settings: where `client.ron` is, reading it,
//! writing it back (atomically, previous file kept as `.bak`), and the process environment.
//! Start-up only, never in the tick.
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
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use bevy::log::{info, warn};
use game_content::config::EnvLookup;

use super::{ClientSettings, Sources, env};

/// Name of the settings file.
pub const FILE_NAME: &str = "client.ron";
/// Folder of the game in the user config folder.
const APP_DIR: &str = "voxel-mmo";

/// The process environment for [`EnvLookup`]. A set but non-Unicode variable reads as "",
/// which no setting accepts: never a silent fallback to a default.
pub fn process_env(name: &str) -> Option<String> {
    match std::env::var(name) {
        Err(VarError::NotPresent) => None,
        value => Some(value.unwrap_or_default()),
    }
}

/// Where `client.ron` is: `VOXEL_CLIENT_CONFIG` if set, else the user config folder, else
/// (no home folder) the working directory, with a warning.
pub fn settings_path(lookup: EnvLookup<'_>) -> (PathBuf, Option<String>) {
    if let Some(path) = lookup(env::CLIENT_CONFIG) {
        return (PathBuf::from(path), None);
    }
    match dirs::config_dir() {
        Some(dir) => (dir.join(APP_DIR).join(FILE_NAME), None),
        None => (
            PathBuf::from(FILE_NAME),
            Some(format!(
                "no user config folder (no home folder?): using {FILE_NAME} in the working \
                 directory"
            )),
        ),
    }
}

/// What to log about the settings once logging is up (the settings are read before the
/// window, and Bevy's `LogPlugin` starts with the app).
#[derive(Debug)]
pub struct SettingsReport {
    pub path: PathBuf,
    /// The effective top-level settings (`ClientSettings`'s `Display`).
    pub summary: String,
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

/// The standalone network client (`game_client` binary).
pub fn load_standalone(lookup: EnvLookup<'_>) -> anyhow::Result<LoadedClientSettings> {
    load(lookup)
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
    let (path, location_warning) = settings_path(lookup);
    let mut warnings: Vec<String> = location_warning.into_iter().collect();
    let mut notes = Vec::new();
    let shown = path.display().to_string();
    // `writable`: an unreadable file (permissions) is never replaced.
    let (text, writable) = match fs::read_to_string(&path) {
        Ok(text) => (Some(text), true),
        Err(e) if e.kind() == ErrorKind::NotFound => (None, true),
        Err(e) => {
            warnings.push(format!(
                "cannot read {shown}: {e}; every client setting is at its default (the file \
                 is left unchanged)"
            ));
            (None, false)
        }
    };
    let loaded = ClientSettings::load(&Sources {
        file: text.as_deref().map(|text| (shown.as_str(), text)),
        env: lookup,
    })?;
    warnings.extend(loaded.warnings);
    if let Some(new_text) = loaded.rewrite.filter(|_| writable) {
        match write_atomically(&path, &new_text, text.is_some()) {
            Ok(()) if text.is_some() => warnings.push(format!(
                "{shown}: rewritten with the corrected settings (the previous file is kept as \
                 {shown}.bak)"
            )),
            Ok(()) => notes.push(format!(
                "{shown} not found: wrote the default settings there"
            )),
            Err(e) => warnings.push(format!("{e:#}; the settings are used but not saved")),
        }
    }
    Ok(LoadedClientSettings {
        report: SettingsReport {
            path,
            summary: loaded.settings.to_string(),
            notes,
            warnings,
        },
        settings: loaded.settings,
    })
}

/// Writes `text` to `path` through a temporary file in the same folder, renamed over it (a
/// crash never leaves half a file); with `backup`, the current file is first copied to
/// `<path>.bak`. Creates the folder.
pub(super) fn write_atomically(path: &Path, text: &str, backup: bool) -> anyhow::Result<()> {
    let shown = path.display();
    if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    if backup {
        let bak = with_suffix(path, ".bak");
        fs::copy(path, &bak).with_context(|| format!("copying {shown} to {}", bak.display()))?;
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
    written.with_context(|| format!("writing {shown}"))
}

/// `path` with `suffix` appended to its file name (`client.ron` -> `client.ron.bak`).
fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(path.as_os_str());
    name.push(suffix);
    PathBuf::from(name)
}
