//! Shared helpers of the layered configuration (ADR 0020, INV-22). The typed configurations
//! (`ServerConfig`, `ClientSettings`, world settings) live in the crates that own them; this
//! module only gives them one way to parse, merge, check and document their layers.
//!
//! The pattern, for each configuration type `Foo`:
//!
//! 1. A `FooLayer` struct with every field `Option<T>` and `#[serde(deny_unknown_fields)]`,
//!    read from its RON file by [`parse_layer`] (`max_players: 64`, no `Some(..)` needed).
//! 2. Each field resolved with [`Sourced::resolve`], lowest precedence first: code default <
//!    file ([`ConfigOrigin::attach`]) < allowlisted `VOXEL_*` variable ([`env_override`]) <
//!    command line. The result keeps the [`ConfigOrigin`] of the winning value.
//! 3. One validation pass ([`check_range`], [`check_ceiling`], rules of the type) pushing
//!    into a [`ConfigErrors`], so every problem is reported at once, then
//!    [`ConfigErrors::into_result`].
//! 4. `Foo::template()` built with [`Template`]: a commented RON file of the defaults, which
//!    must parse back to them (tested per type).
//!
//! No I/O: callers pass file contents and an [`EnvLookup`]; the binaries read the disk and
//! the environment.

mod check;
mod content_dir;
mod error;
mod origin;
mod source;
mod template;

pub use check::{check_ceiling, check_range};
pub use content_dir::DefaultContentDirs;
pub use error::{ConfigError, ConfigErrors};
pub use origin::{ConfigOrigin, Sourced, TextPosition};
pub use source::{EnvLookup, env_override, parse_layer};
pub use template::Template;

#[cfg(test)]
mod tests;
