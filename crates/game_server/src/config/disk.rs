//! The disk and process side of the configuration: where `server.ron` is, writing its
//! template when it is missing, and the process environment. Start-up only, never in the tick.

use std::env::VarError;
use std::fs;
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use game_content::config::{ConfigError, ConfigErrors, DefaultContentDirs, EnvLookup};

use super::key::read_key_file;
use super::{LoadedConfig, ServerConfig, Sources, env};

/// Default path of the server configuration, relative to the working directory.
pub const DEFAULT_CONFIG_PATH: &str = "server.ron";

/// The process environment for [`EnvLookup`]. A set but non-Unicode variable reads as "",
/// which no setting accepts: never a silent fallback to a default (the public dev key, for
/// one).
pub fn process_env(name: &str) -> Option<String> {
    match std::env::var(name) {
        Err(VarError::NotPresent) => None,
        value => Some(value.unwrap_or_default()),
    }
}

/// Where the packs are looked for when no setting names their folder: beside the executable (a
/// built server or game), else in the repository this build comes from.
pub(super) fn default_content_dirs() -> DefaultContentDirs {
    DefaultContentDirs::new(
        std::env::current_exe().ok().as_deref(),
        Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")),
    )
}

/// The default `content_dir`.
pub(super) fn default_content_dir() -> PathBuf {
    default_content_dirs().choose(Path::is_dir)
}

/// `loaded`, or an error naming every folder looked at when the packs are nowhere.
fn with_content(loaded: LoadedConfig) -> anyhow::Result<LoadedConfig> {
    default_content_dirs().check(&loaded.config.content_dir, Path::is_dir)?;
    Ok(loaded)
}

/// Dedicated server: reads `VOXEL_SERVER_CONFIG` (default [`DEFAULT_CONFIG_PATH`]). When the
/// default file does not exist, writes the template there first (and says so in the
/// warnings); a path named by the variable must exist (a typo never silently runs the
/// defaults). Refuses `admins` anybody could pass for (`check_admins_identity`).
pub fn load_dedicated(lookup: EnvLookup<'_>) -> anyhow::Result<LoadedConfig> {
    let named = lookup(env::SERVER_CONFIG);
    let path = named
        .clone()
        .unwrap_or_else(|| DEFAULT_CONFIG_PATH.to_owned());
    let (text, created) = match fs::read_to_string(&path) {
        Ok(text) => (text, false),
        Err(e) if e.kind() == ErrorKind::NotFound && named.is_none() => {
            let template = ServerConfig::template()?;
            write_new(Path::new(&path), &template)?;
            (template, true)
        }
        Err(e) => return Err(e).with_context(|| format!("reading {path}")),
    };
    let mut loaded = load_file(&path, &text, lookup)?;
    check_admins_identity(&loaded.config)?;
    if created {
        loaded.warnings.insert(
            0,
            format!("{path} not found: wrote the default configuration there"),
        );
    }
    with_content(loaded)
}

/// `admins` names players by number, and on a server whose identities anybody can claim
/// ([`ServerConfig::identities_are_forgeable`]) the first to try one is an administrator. The
/// dedicated server only: the integrated one ignores `admins`, the address and the key, and
/// must not refuse a file written for both.
fn check_admins_identity(config: &ServerConfig) -> Result<(), ConfigErrors> {
    let mut errors = ConfigErrors::default();
    if config.identities_are_forgeable() && !config.admins.value.0.is_empty() {
        errors.push(ConfigError {
            field: "admins".to_owned(),
            origin: config.admins.origin.clone(),
            message: format!(
                "anybody on the local network could join as these players and be an \
                 administrator: the server listens on {} with the public development key. Set \
                 {} or {} to a key of your own, or leave `admins` empty (this server's console \
                 keeps every right), or listen on this machine only",
                config.bind_addr.value,
                env::NETCODE_KEY,
                env::NETCODE_KEY_FILE
            ),
        });
    }
    errors.into_result(())
}

/// Integrated server (solo): no file needed. `VOXEL_SERVER_CONFIG`, when set, names a file
/// that must exist (never created: the player did not ask for one). The deprecated
/// `VOXEL_SERVER_ADDR` is ignored here: in a shell set up for `game_client` it means
/// "connect to", and the in-memory server binds nothing.
pub fn load_integrated(lookup: EnvLookup<'_>) -> anyhow::Result<LoadedConfig> {
    let filtered = |name: &str| {
        if name == env::SERVER_ADDR {
            None
        } else {
            lookup(name)
        }
    };
    let lookup: EnvLookup<'_> = &filtered;
    with_content(match lookup(env::SERVER_CONFIG) {
        None => ServerConfig::from_env(lookup)?,
        Some(path) => {
            let text = fs::read_to_string(&path)
                .with_context(|| format!("reading {path} (named by {})", env::SERVER_CONFIG))?;
            load_file(&path, &text, lookup)?
        }
    })
}

fn load_file(path: &str, text: &str, lookup: EnvLookup<'_>) -> anyhow::Result<LoadedConfig> {
    Ok(ServerConfig::load(&Sources {
        file: Some((path, text)),
        env: lookup,
        read_secret_file: &read_key_file,
    })?)
}

/// Creates `path` with `text`, never overwriting an existing file.
fn write_new(path: &Path, text: &str) -> anyhow::Result<()> {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .with_context(|| format!("writing the default configuration to {}", path.display()))
}
