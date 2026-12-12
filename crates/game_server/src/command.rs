//! Commands (step D5-1, ADR 0031): the pure core, without Bevy or network. A command line is
//! cut into tokens with their byte spans ([`tokenize`]), matched against the
//! [`CommandSpec`]s of a [`CommandSpecs`] registry, and parsed into a [`ParsedCommand`] or a
//! [`CommandError`] naming the failing span. A command the issuer may not run is reported
//! exactly as an unknown one ([`parse`]'s `may_run`), so nothing tells which privileged
//! commands exist.
//!
//! Everything is bounded before any work (INV-02): the line's length, the number of tokens.
//! Nothing here panics on any input (proptests in `command/tests.rs`).

mod parse;
mod spec;
mod token;

pub use parse::{ArgValue, ParsedCommand, parse};
pub use spec::{
    ArgKind, ArgSpec, CommandSpec, CommandSpecs, MAX_ARG_NAME_LEN, MAX_ARGS, MAX_NAME_LEN,
    SpecError, valid_command_name,
};
pub use token::{MAX_TOKENS, Token, Tokens, tokenize};

/// A byte range of the command line (`start..end`), always on character boundaries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }
}

/// Why a line is not a command the issuer may run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandError {
    pub kind: CommandErrorKind,
    /// Where in the line: the failing token, or the end of the line for a missing one.
    pub span: Span,
}

/// The kinds of failure: the server's own type, mapped to `game_protocol::CommandFailure` (the
/// wire's, append only) when the reply is built (step D5-4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandErrorKind {
    /// Longer than the server's limit, in bytes.
    TooLong { max: usize },
    /// More tokens than [`MAX_TOKENS`].
    TooManyTokens,
    /// A `"` never closed.
    UnterminatedQuote,
    /// An empty line.
    Empty,
    /// No such command, or one the issuer may not run (never told apart).
    UnknownCommand,
    /// A required argument is missing (its name).
    MissingArgument { name: String },
    /// More arguments than the command takes.
    UnexpectedArgument,
    /// Not a whole number.
    NotAnInteger,
    /// A whole number outside the argument's range.
    OutOfRange { min: i64, max: i64 },
    /// Not one of the argument's choices.
    NotAChoice,
}

/// A failure at `span`.
pub(crate) fn error(kind: CommandErrorKind, span: Span) -> CommandError {
    CommandError { kind, span }
}

#[cfg(test)]
mod tests;
