//! Configuration errors, collected rather than returned one by one: a start must list every
//! problem of every source at once (ADR 0020, "fail loudly").

use std::fmt;

use super::ConfigOrigin;
use crate::bullet_list;

/// One invalid setting: which field, from which source, and why.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub struct ConfigError {
    /// Field path in the configuration (`streaming.radius`); empty for an error that belongs
    /// to no single field, such as a RON syntax error.
    pub field: String,
    pub origin: ConfigOrigin,
    pub message: String,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.field.is_empty() {
            write!(f, "{}: {}", self.origin, self.message)
        } else {
            write!(f, "{}: {}: {}", self.origin, self.field, self.message)
        }
    }
}

/// Every error found while loading one configuration. `Display` lists them all.
#[derive(Clone, PartialEq, Eq, Debug, Default, thiserror::Error)]
#[error("{} configuration error(s):{}", .errors.len(), bullet_list(&self.errors))]
pub struct ConfigErrors {
    errors: Vec<ConfigError>,
}

impl ConfigErrors {
    pub fn push(&mut self, error: ConfigError) {
        self.errors.push(error);
    }

    pub fn is_empty(&self) -> bool {
        self.errors.is_empty()
    }

    pub fn as_slice(&self) -> &[ConfigError] {
        &self.errors
    }

    /// `Ok(value)` when nothing was collected, else every error.
    pub fn into_result<T>(self, value: T) -> Result<T, Self> {
        if self.errors.is_empty() {
            Ok(value)
        } else {
            Err(self)
        }
    }
}
