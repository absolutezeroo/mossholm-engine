//! State keys (step B1-1, ADR 0033): the text that names one block state, the block's name
//! followed by its properties, `mossholm:oak_log[axis=y]`. A world's name table stores these keys
//! (ADR 0009); a block without properties keeps its bare name (`mossholm:stone`).
//!
//! Syntax: `namespace:path`, then optionally `[name=value,name=value]`; every part
//! `[a-z0-9_]+`, at most [`MAX_PROPERTIES`] properties, no property twice, the whole key at
//! most [`MAX_BLOCK_NAME_LEN`] bytes. [`StateKey::parse`] accepts properties in any order (a
//! key stored by an older pack, which resolution reorders or drops: B1-4); a registry accepts
//! only the canonical form ([`StateKey::is_canonical`]: properties sorted by name).

use std::fmt;

use super::{MAX_BLOCK_NAME_LEN, is_valid_name, is_valid_name_part};

/// Most properties one block may have (ADR 0033 decision 1).
pub const MAX_PROPERTIES: usize = 16;

/// A parsed state key: the block's name and its properties as written.
#[derive(Clone, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct StateKey {
    block: String,
    properties: Vec<(String, String)>,
}

/// Why a text is not a state key. Texts print escaped and cut: a key may come from a damaged
/// database or a hostile snapshot.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum StateKeyError {
    #[error("a state key of {len} bytes exceeds {MAX_BLOCK_NAME_LEN}")]
    TooLong { len: usize },
    #[error("invalid block name {0:?}: expected `namespace:path` with `[a-z0-9_]` parts")]
    InvalidBlock(String),
    #[error("property list not closed by `]` in {0:?}")]
    Unclosed(String),
    #[error("text after the property list in {0:?}")]
    Trailing(String),
    #[error("empty property list `[]` in {0:?}")]
    EmptyList(String),
    #[error("property {0:?} is not `name=value` with `[a-z0-9_]` parts")]
    InvalidProperty(String),
    #[error("property {0:?} is written twice")]
    DuplicateProperty(String),
    #[error("more than {MAX_PROPERTIES} properties")]
    TooManyProperties,
}

/// The first bytes of `text`, for an error message.
fn cut(text: &str) -> String {
    text.chars().take(48).collect()
}

impl StateKey {
    /// A key with no property (a block without states).
    pub fn bare(block: &str) -> Result<Self, StateKeyError> {
        Self::parse(block).and_then(|key| {
            if key.properties.is_empty() {
                Ok(key)
            } else {
                Err(StateKeyError::InvalidBlock(cut(block)))
            }
        })
    }

    /// Parses `text`, properties in any order (see the module).
    pub fn parse(text: &str) -> Result<Self, StateKeyError> {
        if text.len() > MAX_BLOCK_NAME_LEN {
            return Err(StateKeyError::TooLong { len: text.len() });
        }
        let (block, list) = match text.split_once('[') {
            None => (text, None),
            Some((block, rest)) => {
                let Some(list) = rest.strip_suffix(']') else {
                    return Err(if rest.contains(']') {
                        StateKeyError::Trailing(cut(text))
                    } else {
                        StateKeyError::Unclosed(cut(text))
                    });
                };
                (block, Some(list))
            }
        };
        if !is_valid_name(block) {
            return Err(StateKeyError::InvalidBlock(cut(block)));
        }
        let mut properties: Vec<(String, String)> = Vec::new();
        if let Some(list) = list {
            if list.is_empty() {
                return Err(StateKeyError::EmptyList(cut(text)));
            }
            for pair in list.split(',') {
                let Some((name, value)) = pair.split_once('=') else {
                    return Err(StateKeyError::InvalidProperty(cut(pair)));
                };
                if !is_valid_name_part(name) || !is_valid_name_part(value) {
                    return Err(StateKeyError::InvalidProperty(cut(pair)));
                }
                if properties.iter().any(|(seen, _)| seen == name) {
                    return Err(StateKeyError::DuplicateProperty(cut(name)));
                }
                if properties.len() == MAX_PROPERTIES {
                    return Err(StateKeyError::TooManyProperties);
                }
                properties.push((name.to_owned(), value.to_owned()));
            }
        }
        Ok(Self {
            block: block.to_owned(),
            properties,
        })
    }

    /// The block's name, `namespace:path`.
    pub fn block(&self) -> &str {
        &self.block
    }

    /// The properties as written: `(name, value)`.
    pub fn properties(&self) -> &[(String, String)] {
        &self.properties
    }

    /// The value of `name`, if written.
    pub fn property(&self, name: &str) -> Option<&str> {
        self.properties
            .iter()
            .find(|(written, _)| written == name)
            .map(|(_, value)| value.as_str())
    }

    /// Whether the properties are sorted by name (the only form a registry holds).
    pub fn is_canonical(&self) -> bool {
        self.properties.windows(2).all(|pair| match pair {
            [(a, _), (b, _)] => a < b,
            _ => true,
        })
    }

    /// This key with its properties sorted by name.
    pub fn canonical(mut self) -> Self {
        self.properties.sort_by(|(a, _), (b, _)| a.cmp(b));
        self
    }
}

impl fmt::Display for StateKey {
    /// The key as text, properties in their current order (canonical once
    /// [`StateKey::canonical`]).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.block)?;
        let mut pairs = self.properties.iter();
        if let Some((name, value)) = pairs.next() {
            write!(f, "[{name}={value}")?;
            for (name, value) in pairs {
                write!(f, ",{name}={value}")?;
            }
            f.write_str("]")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
