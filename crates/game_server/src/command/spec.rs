//! What a command looks like: its name, the capability that lets one run it, and its
//! arguments, from a small closed set of kinds ([`ArgKind`]). The same data will build
//! `/help`, the completion list sent to clients, and what a Wasm mod registers.

use std::collections::BTreeMap;

/// The longest command name, in bytes.
pub const MAX_NAME_LEN: usize = 32;
/// The most arguments a command takes.
pub const MAX_ARGS: usize = 8;

/// What an argument accepts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArgKind {
    /// One token (a word or quoted text).
    Word,
    /// A whole number within `min..=max`.
    Integer { min: i64, max: i64 },
    /// One of these words.
    Choice(Vec<String>),
    /// Everything left on the line, as typed (last argument only).
    Rest,
}

/// One argument of a command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArgSpec {
    pub name: String,
    pub kind: ArgKind,
    /// May be left out: only after every required one.
    pub optional: bool,
}

impl ArgSpec {
    pub fn required(name: &str, kind: ArgKind) -> Self {
        Self {
            name: name.to_owned(),
            kind,
            optional: false,
        }
    }

    pub fn optional(name: &str, kind: ArgKind) -> Self {
        Self {
            name: name.to_owned(),
            kind,
            optional: true,
        }
    }
}

/// A command: its name (what the player types first), a one-line description, the
/// capability one needs to run it (ADR 0031; checked by the caller of `parse`), its arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandSpec {
    pub name: String,
    pub description: String,
    pub capability: String,
    pub args: Vec<ArgSpec>,
}

/// Why a spec is refused at registration (start-up: a programming or mod error, never a
/// player's).
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SpecError {
    #[error(
        "`{0}` is not a command name (1 to 32 of a-z, 0-9, `_`, `-`, an optional `namespace:`)"
    )]
    InvalidName(String),
    #[error("command `{0}` is registered twice")]
    Duplicate(String),
    #[error("command `{0}` takes more than {MAX_ARGS} arguments")]
    TooManyArgs(String),
    #[error("command `{0}`: a required argument after an optional one")]
    RequiredAfterOptional(String),
    #[error("command `{0}`: `Rest` must be the last argument")]
    RestNotLast(String),
    #[error("command `{0}`: an integer range or a choice list is empty")]
    EmptyKind(String),
    #[error("command `{0}`: `{1}` is not a capability name")]
    InvalidCapability(String, String),
    #[error("command `{0}`: argument names must be 1 to {MAX_ARG_NAME_LEN} bytes and distinct")]
    InvalidArgName(String),
}

/// The longest argument name, in bytes (the wire's `MAX_ARG_NAME_BYTES`, for a
/// `MissingArgument` reply).
pub const MAX_ARG_NAME_LEN: usize = game_protocol::MAX_ARG_NAME_BYTES;

/// Whether `name` is a command name: `[a-z0-9_-]` words, at most one `namespace:` prefix,
/// [`MAX_NAME_LEN`] bytes at most.
pub fn valid_command_name(name: &str) -> bool {
    let word = |w: &str| {
        !w.is_empty()
            && w.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
    };
    if name.len() > MAX_NAME_LEN {
        return false;
    }
    match name.split_once(':') {
        Some((namespace, rest)) => word(namespace) && word(rest),
        None => word(name),
    }
}

/// Every command known to the server, by name (ordered: `/help` lists them in order).
#[derive(Clone, Debug, Default)]
pub struct CommandSpecs {
    specs: BTreeMap<String, CommandSpec>,
}

impl CommandSpecs {
    /// Adds `spec`, refused when it is malformed or its name is taken.
    pub fn register(&mut self, spec: CommandSpec) -> Result<(), SpecError> {
        let name = spec.name.clone();
        if !valid_command_name(&name) {
            return Err(SpecError::InvalidName(name));
        }
        if self.specs.contains_key(&name) {
            return Err(SpecError::Duplicate(name));
        }
        if !crate::roles::valid_capability_name(&spec.capability) {
            return Err(SpecError::InvalidCapability(name, spec.capability));
        }
        if spec.args.len() > MAX_ARGS {
            return Err(SpecError::TooManyArgs(name));
        }
        for (index, arg) in spec.args.iter().enumerate() {
            let duplicate = spec
                .args
                .get(..index)
                .is_some_and(|earlier| earlier.iter().any(|other| other.name == arg.name));
            if arg.name.is_empty() || arg.name.len() > MAX_ARG_NAME_LEN || duplicate {
                return Err(SpecError::InvalidArgName(name));
            }
        }
        let mut seen_optional = false;
        for (index, arg) in spec.args.iter().enumerate() {
            if arg.optional {
                seen_optional = true;
            } else if seen_optional {
                return Err(SpecError::RequiredAfterOptional(name));
            }
            match &arg.kind {
                ArgKind::Rest if index + 1 != spec.args.len() => {
                    return Err(SpecError::RestNotLast(name));
                }
                ArgKind::Integer { min, max } if min > max => {
                    return Err(SpecError::EmptyKind(name));
                }
                ArgKind::Choice(choices) if choices.is_empty() => {
                    return Err(SpecError::EmptyKind(name));
                }
                _ => {}
            }
        }
        self.specs.insert(name, spec);
        Ok(())
    }

    /// Takes the command `name` out: a mod's, when the scripts are loaded again.
    pub(crate) fn remove(&mut self, name: &str) {
        self.specs.remove(name);
    }

    pub fn get(&self, name: &str) -> Option<&CommandSpec> {
        self.specs.get(name)
    }

    /// Every command, in name order.
    pub fn iter(&self) -> impl Iterator<Item = &CommandSpec> {
        self.specs.values()
    }
}
