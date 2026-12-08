//! Where a configuration value came from, kept next to the value for errors and for the
//! start-up log of the effective configuration.

use std::fmt;

/// A 1-based line and column in a text file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TextPosition {
    pub line: usize,
    pub column: usize,
}

/// The source of a configuration value or of an error. Precedence, lowest first: `Default`,
/// `File`, `Env`, `Cli`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ConfigOrigin {
    /// The code default.
    Default,
    /// A RON file. `position` is known for parse errors only: serde does not report where a
    /// successfully read value was written.
    File {
        path: String,
        position: Option<TextPosition>,
    },
    /// An allowlisted `VOXEL_*` environment variable.
    Env { name: &'static str },
    /// A command-line flag, such as `--bind`.
    Cli { flag: &'static str },
}

impl ConfigOrigin {
    /// A file, without a position (the origin of every value read from it).
    pub fn file(path: impl Into<String>) -> Self {
        Self::File {
            path: path.into(),
            position: None,
        }
    }

    /// Tags a layer's field with this origin: `None` (not set in this layer) stays `None`.
    pub fn attach<T>(&self, value: Option<T>) -> Option<Sourced<T>> {
        value.map(|value| Sourced::new(value, self.clone()))
    }
}

impl fmt::Display for ConfigOrigin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Default => f.write_str("default"),
            Self::File {
                path,
                position: None,
            } => f.write_str(path),
            Self::File {
                path,
                position: Some(TextPosition { line, column }),
            } => write!(f, "{path}:{line}:{column}"),
            Self::Env { name } => write!(f, "env {name}"),
            Self::Cli { flag } => write!(f, "cli {flag}"),
        }
    }
}

/// A configuration value and the source it came from.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Sourced<T> {
    pub value: T,
    pub origin: ConfigOrigin,
}

impl<T> Sourced<T> {
    pub fn new(value: T, origin: ConfigOrigin) -> Self {
        Self { value, origin }
    }

    /// The last set override wins, else the code default. `overrides` are in increasing
    /// precedence: file, environment, command line.
    pub fn resolve(default: T, overrides: impl IntoIterator<Item = Option<Sourced<T>>>) -> Self {
        overrides
            .into_iter()
            .flatten()
            .last()
            .unwrap_or_else(|| Self::new(default, ConfigOrigin::Default))
    }
}

/// `value (origin)`, the line format of the start-up log.
impl<T: fmt::Display> fmt::Display for Sourced<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.value, self.origin)
    }
}
