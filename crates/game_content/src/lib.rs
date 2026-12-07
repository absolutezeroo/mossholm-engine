//! Content packs: the base game and mods are directories of RON files (`pack.ron`,
//! `blocks.ron`), loaded by the same code into a [`game_voxel::BlockRegistry`].
//! Plan and format rationale: report "Contenu modulaire et mods voxel"; rules: `AGENTS.md`.
//!
//! No Bevy and no file I/O: every function takes the file *contents* as `&str`, the binaries
//! read the disk. Loading runs in two passes: serde checks syntax and types (errors carry a
//! line and column), then [`validate`] checks the cross-cutting rules and reports every
//! violation at once.

mod blocks;
mod pack;

pub use blocks::{BlockEntry, build_core_registry, load_core_pack, parse_blocks, validate};
pub use pack::{CORE_PACK_ID, Dependency, PackManifest, is_valid_pack_id, parse_manifest};
/// Re-exported so callers build and compare versions with the same `semver` as the manifest.
pub use semver::{Version, VersionReq};

use game_voxel::RegistryError;

/// A syntax or type error in one RON file, at a 1-based line and column.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
#[error("{line}:{col}: {message}")]
pub struct ParseError {
    pub line: usize,
    pub col: usize,
    pub message: String,
}

/// A rule broken by otherwise well-formed content. [`validate`] returns all of them.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum ContentError {
    #[error("invalid pack id `{0}`: expected `[a-z0-9_]+`")]
    InvalidPackId(String),
    #[error("invalid dependency id `{0}`: expected `[a-z0-9_]+`")]
    InvalidDependencyId(String),
    #[error("invalid block name `{0}`: expected `namespace:path` with `[a-z0-9_]` parts")]
    InvalidName(String),
    #[error("block `{name}` is outside the namespace of pack `{pack}`")]
    WrongNamespace { name: String, pack: String },
    #[error("block `{0}` is defined twice")]
    Duplicate(String),
    #[error("expected the `{CORE_PACK_ID}` pack, found `{0}`")]
    NotCore(String),
    #[error("the `{CORE_PACK_ID}` pack must define `{}`", game_voxel::AIR_NAME)]
    MissingAir,
}

/// Why a pack could not become a registry. The `Display` names the file.
#[derive(PartialEq, Eq, Debug, thiserror::Error)]
pub enum LoadError {
    #[error("pack.ron:{0}")]
    Manifest(ParseError),
    #[error("blocks.ron:{0}")]
    Blocks(ParseError),
    #[error("{} content error(s):{}", .0.len(), bullet_list(.0))]
    Invalid(Vec<ContentError>),
    #[error(transparent)]
    Registry(#[from] RegistryError),
}

fn bullet_list(errors: &[ContentError]) -> String {
    errors.iter().map(|e| format!("\n  - {e}")).collect()
}

/// Deserializes one RON document, mapping `ron`'s error to our own type so `ron` does not
/// leak into the public API.
fn parse_ron<T: serde::de::DeserializeOwned>(src: &str) -> Result<T, ParseError> {
    ron::from_str(src).map_err(|e| ParseError {
        line: e.span.start.line,
        col: e.span.start.col,
        message: e.code.to_string(),
    })
}
