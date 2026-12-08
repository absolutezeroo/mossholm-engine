//! Reading one layer from its source: a RON file's contents, or one environment variable.

use std::{fmt::Display, str::FromStr};

use ron::extensions::Extensions;
use serde::de::DeserializeOwned;

use super::{ConfigError, ConfigErrors, ConfigOrigin, Sourced, TextPosition};
use crate::parse_ron_with;

/// Reads one environment variable: `|name| std::env::var(name).ok()` in a binary, a fixed
/// table in tests. A borrowed closure so `game_content` never touches the process
/// environment itself.
pub type EnvLookup<'a> = &'a dyn Fn(&str) -> Option<String>;

/// Parses a layer file. `L` has every field `Option` and `#[serde(deny_unknown_fields)]`, so a
/// typo fails with its position instead of being ignored. `implicit_some` lets the file write
/// `radius: 8` rather than `radius: Some(8)`. `path` only names the file in errors.
pub fn parse_layer<L: DeserializeOwned>(text: &str, path: &str) -> Result<L, ConfigError> {
    let options = ron::Options::default().with_default_extension(Extensions::IMPLICIT_SOME);
    parse_ron_with(&options, text).map_err(|e| ConfigError {
        field: String::new(),
        origin: ConfigOrigin::File {
            path: path.to_owned(),
            position: Some(TextPosition {
                line: e.line,
                column: e.col,
            }),
        },
        message: e.message,
    })
}

/// Reads the allowlisted variable `name` overriding `field`, parsed with the field's own type.
/// Unset gives `None`; a value that does not parse is pushed into `errors`, naming the
/// variable. The value itself is not echoed in the error, so a mistaken secret is not logged.
pub fn env_override<T>(
    lookup: EnvLookup<'_>,
    field: &str,
    name: &'static str,
    errors: &mut ConfigErrors,
) -> Option<Sourced<T>>
where
    T: FromStr,
    T::Err: Display,
{
    let origin = ConfigOrigin::Env { name };
    match lookup(name)?.parse() {
        Ok(value) => Some(Sourced::new(value, origin)),
        Err(e) => {
            errors.push(ConfigError {
                field: field.to_owned(),
                origin,
                message: format!("invalid value: {e}"),
            });
            None
        }
    }
}
