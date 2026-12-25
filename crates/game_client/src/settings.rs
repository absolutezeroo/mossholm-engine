//! Client settings (ADR 0020, INV-22): `client.ron` in the user config folder < allowlisted
//! `VOXEL_*` variables (no command-line flag yet), read once at start-up, never in the tick;
//! written again in game through [`SettingsStore`] (ADR 0048).
//!
//! The client file is the one scope that **recovers** (ADR 0020, amendment of 2026-12-09): it
//! is written by the game, so a faulty value (wrong type, out of range, unknown name) is reset
//! to its default with a warning naming it and its position, and the file is rewritten with
//! the remaining values (atomically, the player's own kept as `client.ron.faulty`); the title
//! says it ([`Reset`]). A missing file is created. Environment variables are a developer's
//! explicit choice: an invalid one stops the start, as on the server.
//!
//! - [`ClientSettings::load`]: pure, from the file's contents and an environment lookup.
//! - [`load_standalone`] / [`load_integrated`]: the disk side for each binary.
//! - [`ClientSettings::template`]: the default file, committed as `config/client.ron.example`
//!   (`cargo xtask config-template`).
//! - [`ClientSettings::insert_into`]: the resources, inserted before the plugins read them.
//!
//! The file has one section per settings resource (`debug`, `free_camera`, `meshing`,
//! `fly`, `orbit_camera`, `animation`, `appearance`, `interface`, `keys`, `video`, `fog`, `far_view`, `fall`, `connection`,
//! `remote`; the `toon` and `lighting` sections of older files are unknown settings, removed
//! with a warning: ADR 0044),
//! listed once, in file order, by the `sections!` table in `layer.rs`: each resource's
//! `Default` stays the code default and the file only overrides it. Each field may carry what the
//! options menu shows ([`FieldMeta`]), and changes in game through [`change_setting`] only.
//! The settings the packs declare ([`PackOptions`]) have no resource: their values are the
//! store's, written in the `mods` map. Colours and graph scales stay code values.

mod disk;
mod edit;
pub(crate) mod fields;
mod layer;
mod locate;
pub(crate) mod packs;
mod player_folder;
pub(crate) mod read;
mod sections;
mod store;
mod top_level;
mod view;
mod writer;

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::str::FromStr;

use bevy::prelude::*;
use game_content::config::{
    ConfigErrors, ConfigOrigin, EnvLookup, Sourced, check_range, env_override,
};
use game_net::DEFAULT_SERVER_PORT;

pub use disk::{
    FILE_NAME, LoadedClientSettings, SettingsReport, load_integrated, load_standalone, process_env,
    settings_path,
};
#[cfg(test)]
pub(crate) use edit::setting_fields;
pub use edit::{Save, SettingError, change_setting};
pub use fields::{Apply, FieldKind, FieldMeta, FieldValue, Level, Page, Scale, SettingKey};
pub use layer::{ClientSettingsLayer, Reset, SETTINGS_VERSION};
pub use packs::PackOptions;
pub use player_folder::{TakenOver, data_dir, take_over_old_folders};
pub use store::{SaveStatus, SettingsStore};
pub use view::ViewDistance;

use crate::content::default_content_dir;
use fields::FieldType;
use layer::Sections;
pub(crate) use store::plugin;
use store::{Forced, StoreInfo};

/// The allowlisted environment variables of the client (one per overridable field, ADR
/// 0020).
pub mod env {
    /// Path of the client settings file (default: `client.ron` in the user config folder).
    pub const CLIENT_CONFIG: &str = "VOXEL_CLIENT_CONFIG";
    /// `connect_addr`: the server the standalone client joins, `ip:port`.
    pub const CONNECT_ADDR: &str = "VOXEL_CONNECT_ADDR";
    /// Deprecated alias of [`CONNECT_ADDR`], read with a warning for one release (ADR 0020:
    /// on the server the same name meant "bind").
    pub const SERVER_ADDR: &str = "VOXEL_SERVER_ADDR";
    /// netcode client id (`u64`, default random): two clients of one server need two ids.
    /// Not in the file (an identity, not a preference).
    pub const CLIENT_ID: &str = "VOXEL_CLIENT_ID";
    /// `view_distance`, in chunks.
    pub const VIEW_DISTANCE: &str = "VOXEL_VIEW_DISTANCE";
    /// `content_dir`: the folder holding the content packs.
    pub const CONTENT_DIR: &str = "VOXEL_CONTENT_DIR";
}

/// Default `connect_addr`: a server on this machine, on the default port.
pub const DEFAULT_CONNECT_ADDR: SocketAddr =
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), DEFAULT_SERVER_PORT);

/// The effective client settings: the top-level values with their source, and the settings
/// resources with the file's overrides applied.
#[derive(Clone, Debug)]
pub struct ClientSettings {
    /// The server the standalone client joins (unused by single player).
    pub connect_addr: Sourced<SocketAddr>,
    /// `VOXEL_CLIENT_ID`; unset, a random id per process (`ServerTarget::new`).
    pub client_id: Option<Sourced<u64>>,
    pub view_distance: Sourced<ViewDistance>,
    pub content_dir: Sourced<PathBuf>,
    /// The settings resource of each section of the file (`sections.debug`, ...).
    pub(crate) sections: Sections,
    /// `section.field = value` for each section value the file set (the start-up log).
    pub(crate) file_values: Vec<String>,
    /// The file's own values (no environment override), kept to write it again in game.
    pub(crate) file_layer: ClientSettingsLayer,
    /// The settings of the packs, declared to the store ([`ClientSettings::with_packs`]).
    pub(crate) packs: Vec<packs::PackSetting>,
    /// The file was written by a newer game: never written by this one.
    pub(crate) newer_file: bool,
    /// Where the file is and whether the game may write it; `None` without a file (tests,
    /// tools): nothing is saved.
    pub(crate) store: Option<StoreInfo>,
    /// What the title tells the player of a faulty file.
    pub(crate) notice: Option<String>,
}

/// A path from an environment variable: an empty value (also what a non-Unicode one reads as,
/// [`process_env`]) is an error naming the variable, never the path `""`.
pub(crate) struct PathValue(pub PathBuf);

impl FromStr for PathValue {
    type Err = &'static str;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.is_empty() {
            Err("expected a path, found an empty value (or one that is not valid Unicode)")
        } else {
            Ok(Self(PathBuf::from(s)))
        }
    }
}

/// Where [`ClientSettings::load`] reads from.
pub struct Sources<'a> {
    /// `(path, contents)` of the settings file; `None` when it does not exist.
    pub file: Option<(&'a str, &'a str)>,
    pub env: EnvLookup<'a>,
}

/// Loaded settings, the warnings to log once logging is up, and the file to write.
#[derive(Debug)]
pub struct LoadedSettings {
    pub settings: ClientSettings,
    pub warnings: Vec<String>,
    /// The new contents of the file when it must be (re)written: missing, or repaired.
    pub rewrite: Option<String>,
    /// What the file's mistakes cost.
    pub reset: Reset,
}

impl ClientSettings {
    /// Merges `sources` (default < file < environment): faulty file values are reset with a
    /// warning (see the module doc); invalid environment variables are errors, every one
    /// reported at once.
    pub fn load(sources: &Sources<'_>) -> Result<LoadedSettings, ConfigErrors> {
        let mut errors = ConfigErrors::default();
        let (layer, mut warnings, rewrite, newer_file, file, reset) = match sources.file {
            // A missing file is created from the defaults.
            None => (
                ClientSettingsLayer::default(),
                Vec::new(),
                true,
                false,
                ConfigOrigin::Default,
                Reset::Nothing,
            ),
            Some((path, text)) => {
                let read = layer::read_file(text, path);
                (
                    read.layer,
                    read.warnings,
                    read.rewrite,
                    read.newer,
                    ConfigOrigin::file(path),
                    read.reset,
                )
            }
        };
        // Written from the file's own values: an environment override is never saved.
        let rewrite = if rewrite {
            Some(layer::write_file(&layer)?)
        } else {
            None
        };
        // Before `content_dir` is moved out of `layer` below.
        let sections = layer.sections();
        let file_values = layer.section_values();
        let file_layer = layer.clone();

        let lookup = sources.env;
        // The deprecated name is not even parsed when the new one is set: a stale invalid
        // alias must not stop the client.
        let new_set = lookup(env::CONNECT_ADDR).is_some();
        let new_addr = env_override(lookup, "connect_addr", env::CONNECT_ADDR, &mut errors);
        let old_addr = if new_set {
            None
        } else {
            env_override(lookup, "connect_addr", env::SERVER_ADDR, &mut errors)
        };
        if lookup(env::SERVER_ADDR).is_some() {
            warnings.push(format!(
                "{} is deprecated: use {}{}",
                env::SERVER_ADDR,
                env::CONNECT_ADDR,
                if new_set {
                    " (both are set: the old one is ignored)"
                } else {
                    ""
                }
            ));
        }
        let connect_addr = Sourced::resolve(
            DEFAULT_CONNECT_ADDR,
            [file.attach(layer.connect_addr), old_addr, new_addr],
        );
        let client_id = env_override(lookup, "client_id", env::CLIENT_ID, &mut errors);
        let view = Sourced::resolve(
            ViewDistance::DEFAULT.chunks(),
            [
                file.attach(layer.view_distance),
                env_override(lookup, "view_distance", env::VIEW_DISTANCE, &mut errors),
            ],
        );
        // The file's value is already checked (and reset if faulty); this checks the
        // environment's.
        check_range("view_distance", &view, ViewDistance::RANGE, &mut errors);
        let view_distance = Sourced::new(
            ViewDistance::new(view.value).unwrap_or_default(),
            view.origin,
        );
        let content_dir = Sourced::resolve(
            default_content_dir(),
            [
                file.attach(layer.content_dir),
                env_override::<PathValue>(lookup, "content_dir", env::CONTENT_DIR, &mut errors)
                    .map(|path| Sourced::new(path.value.0, path.origin)),
            ],
        );
        let settings = Self {
            connect_addr,
            client_id,
            view_distance,
            content_dir,
            sections,
            file_values,
            file_layer,
            packs: Vec::new(),
            newer_file,
            store: None,
            notice: None,
        };
        errors.into_result(LoadedSettings {
            settings,
            warnings,
            rewrite,
            reset,
        })
    }

    /// The code defaults and the environment only (no file): tests and headless tools.
    pub fn from_env(lookup: EnvLookup<'_>) -> Result<Self, ConfigErrors> {
        Self::load(&Sources {
            file: None,
            env: lookup,
        })
        .map(|loaded| loaded.settings)
    }

    /// The default `client.ron`: every value commented at its code default. Committed as
    /// `config/client.ron.example`; written by the game when the file is missing.
    pub fn template() -> Result<String, ConfigErrors> {
        layer::write_file(&ClientSettingsLayer::default())
    }

    /// The settings an environment variable forces: the game never changes nor writes them.
    fn forced(&self) -> Vec<Forced> {
        let forced = |key, origin: &ConfigOrigin, value| match origin {
            ConfigOrigin::Env { name } => Some(Forced {
                key,
                variable: name,
                value,
            }),
            _ => None,
        };
        [
            forced(
                top_level::CONNECT_ADDR,
                &self.connect_addr.origin,
                self.connect_addr.value.to_value(),
            ),
            forced(
                top_level::VIEW_DISTANCE,
                &self.view_distance.origin,
                self.view_distance.value.chunks().to_value(),
            ),
            forced(
                top_level::CONTENT_DIR,
                &self.content_dir.origin,
                self.content_dir.value.to_value(),
            ),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// With the settings the packs of the content folder declare.
    pub(crate) fn with_packs(self, packs: Vec<packs::PackSetting>) -> Self {
        Self { packs, ..self }
    }

    /// Inserts the settings resources into `app`. Call it before adding the client's plugins:
    /// they only `init_resource` (which keeps an inserted value), and some read a value when
    /// they are built (`DebugSettings::graph_history`, `gpu_timings`). What a faulty file cost is
    /// for the first title to tell.
    pub fn insert_into(self, app: &mut App) -> &mut App {
        app.insert_resource(self.view_distance.value);
        let forced = self.forced();
        if let Some(info) = self.store {
            let mut store = SettingsStore::new(
                info,
                self.file_layer,
                forced,
                std::sync::Arc::new(disk::write_file_atomically),
            );
            store.declare(self.packs);
            app.insert_resource(store);
        }
        if let Some(notice) = self.notice {
            crate::session::tell_at_start(app, notice);
        }
        self.sections.insert_into(app);
        app
    }
}

/// The start-up log: one `name = value (origin)` line per top-level setting, then the section
/// values the file set. The connect address shows only its origin (no IP address in `info`
/// logs, INV-13): `SettingsReport::log` writes it at `debug` level.
impl fmt::Display for ClientSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "  connect_addr = [debug level] ({})",
            self.connect_addr.origin
        )?;
        match &self.client_id {
            Some(id) => writeln!(f, "  client_id = {id}")?,
            None => writeln!(f, "  client_id = random (default)")?,
        }
        writeln!(f, "  view_distance = {}", self.view_distance)?;
        write!(
            f,
            "  content_dir = {} ({})",
            self.content_dir.value.display(),
            self.content_dir.origin
        )?;
        for value in &self.file_values {
            write!(f, "\n  {value} (file)")?;
        }
        Ok(())
    }
}

/// The texts written by a [`store_for_tests`].
#[cfg(test)]
pub(crate) type WrittenFiles = std::sync::Arc<std::sync::Mutex<Vec<String>>>;

/// A store that writes into memory, for the tests of what uses one. `forced`: the settings an
/// environment variable forces.
#[cfg(test)]
pub(crate) fn store_for_tests(
    forced: Vec<(SettingKey, &'static str, FieldValue)>,
) -> (SettingsStore, WrittenFiles) {
    let written = WrittenFiles::default();
    let files = std::sync::Arc::clone(&written);
    let store = SettingsStore::new(
        StoreInfo {
            path: "client.ron".into(),
            read_only: None,
            exists: false,
            repaired: false,
        },
        ClientSettingsLayer::default(),
        forced
            .into_iter()
            .map(|(key, variable, value)| Forced {
                key,
                variable,
                value,
            })
            .collect(),
        std::sync::Arc::new(move |_, text, _| {
            files.lock().unwrap().push(text.to_owned());
            Ok(())
        }),
    );
    (store, written)
}

#[cfg(test)]
mod tests;
