//! Server configuration (ADR 0020, INV-22): `server.ron` < allowlisted `VOXEL_*` variables,
//! merged with the shared helpers of `game_content::config`, validated once (every error at
//! once), then the X1 exposure barrier (INV-20) on the merged bind address, so no source can
//! skip it.
//!
//! - [`ServerConfig::load`]: pure, from file contents and an environment lookup (tested).
//! - [`load_dedicated`] / [`load_integrated`]: the disk side for each binary.
//! - [`ServerConfig::template`]: the commented default file, written when `server.ron` is
//!   missing and committed as `config/server.ron.example` (`cargo xtask config-template`).
//! - The netcode key never comes from the file: `VOXEL_NETCODE_KEY` or
//!   `VOXEL_NETCODE_KEY_FILE`, held in a redacting [`NetcodeKey`].

mod disk;
mod exposure;
mod key;
mod settings;

pub use disk::{DEFAULT_CONFIG_PATH, load_dedicated, load_integrated, process_env};
pub use exposure::{Exposure, ExposureError, check_exposure};
pub use key::NetcodeKey;
pub(crate) use settings::Sources;
pub use settings::{
    DEFAULT_BIND_ADDR, DEFAULT_MAX_PLAYERS, LOAD_TEST_MAX_PLAYERS, LoadedConfig, MAX_PLAYERS,
    ServerConfig,
};

/// The allowlisted environment variables (one per overridable field, ADR 0020).
pub mod env {
    /// Path of the server configuration file (default [`super::DEFAULT_CONFIG_PATH`]).
    pub const SERVER_CONFIG: &str = "VOXEL_SERVER_CONFIG";
    /// `bind_addr`: UDP socket address to bind, e.g. `127.0.0.1:5000`.
    pub const BIND_ADDR: &str = "VOXEL_BIND_ADDR";
    /// Deprecated alias of [`BIND_ADDR`], read with a warning for one release (ADR 0020: the
    /// client's `VOXEL_SERVER_ADDR` means "connect to").
    pub const SERVER_ADDR: &str = "VOXEL_SERVER_ADDR";
    /// `allow_lan`: `1` allows an explicit private LAN bind address (INV-20), `0` refuses it.
    pub const ALLOW_LAN: &str = "VOXEL_ALLOW_LAN";
    /// `world_name`: the world to open or create (`worlds_dir/world_name/`).
    pub const WORLD: &str = "VOXEL_WORLD";
    /// `worlds_dir`: the folder holding the worlds.
    pub const WORLDS_DIR: &str = "VOXEL_WORLDS_DIR";
    /// `seed` (`u64`, decimal): the seed of a new world only.
    pub const SEED: &str = "VOXEL_SEED";
    /// `spawn_pregen_radius`, in chunks.
    pub const SPAWN_PREGEN_RADIUS: &str = "VOXEL_SPAWN_PREGEN_RADIUS";
    /// Deprecated alias of [`SPAWN_PREGEN_RADIUS`] (the radius of the finite world before
    /// step S3), read with a warning for one release.
    pub const WORLD_RADIUS: &str = "VOXEL_WORLD_RADIUS";
    /// `content_dir`: the folder holding the content packs.
    pub const CONTENT_DIR: &str = "VOXEL_CONTENT_DIR";
    /// netcode private key: 64 hexadecimal digits (32 bytes). Never in a file of settings.
    pub const NETCODE_KEY: &str = "VOXEL_NETCODE_KEY";
    /// Path of a file holding the netcode key (64 hexadecimal digits, surrounding blanks
    /// ignored): a mounted secret, out of the process environment.
    pub const NETCODE_KEY_FILE: &str = "VOXEL_NETCODE_KEY_FILE";
}

#[cfg(test)]
mod tests;
