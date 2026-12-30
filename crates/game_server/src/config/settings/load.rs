//! Loading: the file and the allowlisted variables merged into one [`ServerConfig`], and what a
//! caller may still choose before the world is opened.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::str::FromStr;

use game_content::config::{
    ConfigErrors, ConfigOrigin, EnvLookup, Sourced, check_range, env_override, parse_layer,
};

use super::{
    CONFIG_VERSION, DEFAULT_BIND_ADDR, DEFAULT_MAX_PLAYERS, DEFAULT_SEED, Resolved, ServerConfig,
    ServerConfigLayer,
};
use crate::config::disk::default_content_dir;
use crate::config::env;
use crate::config::key::{ReadFile, load_key, read_key_file};
use crate::exposure::Exposure;
use crate::world::{DEFAULT_SPAWN_PREGEN_RADIUS, DEFAULT_WORLD_NAME, DEFAULT_WORLDS_DIR};

/// Where [`ServerConfig::load`] reads from.
pub(crate) struct Sources<'a> {
    /// `(path, contents)` of the configuration file, if any.
    pub file: Option<(&'a str, &'a str)>,
    pub env: EnvLookup<'a>,
    /// Reads the file named by `VOXEL_NETCODE_KEY_FILE`.
    pub read_secret_file: ReadFile<'a>,
}

/// A loaded configuration and the warnings to log once logging is up (deprecated names,
/// template written).
#[derive(Debug)]
pub struct LoadedConfig {
    pub config: ServerConfig,
    pub warnings: Vec<String>,
}

/// `VOXEL_ALLOW_LAN`: `1` or `0`, anything else is an error (never a silent "no").
struct Flag(bool);

impl FromStr for Flag {
    type Err = &'static str;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "1" => Ok(Self(true)),
            "0" => Ok(Self(false)),
            _ => Err("expected 1 or 0"),
        }
    }
}

impl ServerConfig {
    /// Merges `sources` (default < file < environment) and validates the result, reporting
    /// every error at once. Pure apart from `read_secret_file` and the search of the default
    /// content folder.
    pub(crate) fn load(sources: &Sources<'_>) -> Result<LoadedConfig, ConfigErrors> {
        let mut errors = ConfigErrors::default();
        let mut warnings = Vec::new();
        let lookup = sources.env;
        let (mut layer, file) = match sources.file {
            None => (ServerConfigLayer::default(), ConfigOrigin::Default),
            Some((path, text)) => {
                let layer = parse_layer(text, path).unwrap_or_else(|e| {
                    errors.push(e);
                    ServerConfigLayer::default()
                });
                (layer, ConfigOrigin::file(path))
            }
        };

        let version = from_file(&file, CONFIG_VERSION, layer.version);
        check_range(
            "version",
            &version,
            CONFIG_VERSION..=CONFIG_VERSION,
            &mut errors,
        );

        // The deprecated name first: the new one wins when both are set.
        let old_addr = env_override(lookup, "bind_addr", env::SERVER_ADDR, &mut errors);
        let new_addr = env_override(lookup, "bind_addr", env::BIND_ADDR, &mut errors);
        if lookup(env::SERVER_ADDR).is_some() {
            warnings.push(format!(
                "{} is deprecated: use {}{}",
                env::SERVER_ADDR,
                env::BIND_ADDR,
                if new_addr.is_some() {
                    " (both are set: the old one is ignored)"
                } else {
                    ""
                }
            ));
        }
        let bind_addr = Sourced::resolve(
            DEFAULT_BIND_ADDR,
            [file.attach(layer.bind_addr), old_addr, new_addr],
        );
        let allow_lan = Sourced::resolve(
            false,
            [
                file.attach(layer.allow_lan),
                env_override::<Flag>(lookup, "allow_lan", env::ALLOW_LAN, &mut errors)
                    .map(|flag| Sourced::new(flag.value.0, flag.origin)),
            ],
        );
        // `take`: the layer goes whole to `assemble` below, with its file-only settings.
        let world_name = Sourced::resolve(
            DEFAULT_WORLD_NAME.to_owned(),
            [
                file.attach(layer.world_name.take()),
                env_override(lookup, "world_name", env::WORLD, &mut errors),
            ],
        );
        let worlds_dir = Sourced::resolve(
            PathBuf::from(DEFAULT_WORLDS_DIR),
            [
                file.attach(layer.worlds_dir.take()),
                env_override(lookup, "worlds_dir", env::WORLDS_DIR, &mut errors),
            ],
        );
        let seed = Sourced::resolve(
            DEFAULT_SEED,
            [
                file.attach(layer.seed),
                env_override(lookup, "seed", env::SEED, &mut errors),
            ],
        );
        // Deprecated names first, each source's new name wins over its old one.
        let old_radius_env = env_override(
            lookup,
            "spawn_pregen_radius",
            env::WORLD_RADIUS,
            &mut errors,
        );
        let new_radius_env = env_override(
            lookup,
            "spawn_pregen_radius",
            env::SPAWN_PREGEN_RADIUS,
            &mut errors,
        );
        let renamed = "the world is generated on demand: it now only sizes the spawn area \
                       generated at startup";
        if layer.world_radius.is_some() {
            warnings.push(format!(
                "{file}: world_radius is deprecated, use spawn_pregen_radius ({renamed}){}",
                if layer.spawn_pregen_radius.is_some() {
                    "; both are set: world_radius is ignored"
                } else {
                    ""
                }
            ));
        }
        if lookup(env::WORLD_RADIUS).is_some() {
            warnings.push(format!(
                "{} is deprecated, use {} ({renamed}){}",
                env::WORLD_RADIUS,
                env::SPAWN_PREGEN_RADIUS,
                if new_radius_env.is_some() {
                    "; both are set: the old one is ignored"
                } else {
                    ""
                }
            ));
        }
        let spawn_pregen_radius = Sourced::resolve(
            DEFAULT_SPAWN_PREGEN_RADIUS,
            [
                file.attach(layer.world_radius),
                file.attach(layer.spawn_pregen_radius),
                old_radius_env,
                new_radius_env,
            ],
        );
        let content_dir = Sourced::resolve(
            default_content_dir(),
            [
                file.attach(layer.content_dir.take()),
                env_override(lookup, "content_dir", env::CONTENT_DIR, &mut errors),
            ],
        );
        let resolved = Resolved {
            exposure: Exposure::Loopback,
            max_players: from_file(&file, DEFAULT_MAX_PLAYERS, layer.max_players),
            netcode_key: load_key(lookup, sources.read_secret_file, &mut errors),
            bind_addr,
            allow_lan,
            world_name,
            worlds_dir,
            seed,
            allow_cheats: Sourced::resolve(false, [file.attach(layer.allow_cheats)]),
            on_death: Sourced::resolve(None, [file.attach(layer.on_death.map(Some))]),
            mode: Sourced::resolve(None, [file.attach(layer.mode.take().map(Some))]),
            game_pack: Sourced::resolve(String::new(), [file.attach(layer.game_pack.take())]),
            packs: Sourced::resolve(BTreeSet::new(), [file.attach(layer.packs.take())]),
            spawn_pregen_radius,
            pregen_from_world_radius: layer.world_radius.is_some()
                && layer.spawn_pregen_radius.is_none(),
            content_dir,
        };
        let mut config = Self::assemble(&file, layer, resolved);
        // Unset, the quota follows a lowered global cap: lowering one cap is enough.
        if config.max_modified_chunks_per_client.origin == ConfigOrigin::Default {
            config.max_modified_chunks_per_client.value = config
                .max_modified_chunks_per_client
                .value
                .min(config.max_modified_chunks.value);
        }
        config.validate(errors).map(|exposure| LoadedConfig {
            config: Self { exposure, ..config },
            warnings,
        })
    }

    /// The defaults with the environment only (no file): tests and the integrated server
    /// without `VOXEL_SERVER_CONFIG`.
    pub fn from_env(lookup: EnvLookup<'_>) -> Result<LoadedConfig, ConfigErrors> {
        Self::load(&Sources {
            file: None,
            env: lookup,
            read_secret_file: &read_key_file,
        })
    }

    /// The game pack this configuration asks for, if any (`game_pack`, ADR 0039 amendment).
    #[must_use]
    pub fn requested_game_pack(&self) -> Option<&str> {
        Some(self.game_pack.value.as_str()).filter(|id| !id.is_empty())
    }

    /// The add-on packs this configuration asks for (`packs`, ADR 0072): an empty list set in the
    /// file asks for none, no list leaves an existing world its own.
    #[must_use]
    pub fn requested_packs(&self) -> Option<&BTreeSet<String>> {
        (self.packs.origin != ConfigOrigin::Default).then_some(&self.packs.value)
    }

    /// The world the game's menu chose: replaces `world_name` whatever set it;
    /// the name is checked when the world opens (`validate_world_name`). Its seed is the
    /// world's own: a seed set by `VOXEL_SEED` or a file is dropped, or it would refuse every
    /// world made with another seed (a chosen world is opened, never created).
    pub fn choose_world(&mut self, name: String) {
        self.world_name = Sourced::new(name, ConfigOrigin::Default);
        self.seed = Sourced::new(DEFAULT_SEED, ConfigOrigin::Default);
        // Its cheats, its game and its packs are its own too (chosen when it was created).
        self.allow_cheats = Sourced::new(false, ConfigOrigin::Default);
        self.on_death = Sourced::new(None, ConfigOrigin::Default);
        self.mode = Sourced::new(None, ConfigOrigin::Default);
        self.game_pack = Sourced::new(String::new(), ConfigOrigin::Default);
        self.packs = Sourced::new(BTreeSet::new(), ConfigOrigin::Default);
    }

    /// The integrated server's worlds folder, from its caller (the `game` binary: the
    /// player's data folder). It only replaces the **code default**: a `worlds_dir` set by
    /// `server.ron` or `VOXEL_WORLDS_DIR` still wins (ADR 0020 precedence).
    pub fn default_worlds_dir(&mut self, dir: PathBuf) {
        if self.worlds_dir.origin == ConfigOrigin::Default {
            self.worlds_dir.value = dir;
        }
    }
}

/// A field only the file can set (no environment variable): the file's value, else `default`.
pub(super) fn from_file<T>(file: &ConfigOrigin, default: T, value: Option<T>) -> Sourced<T> {
    Sourced::resolve(default, [file.attach(value)])
}
