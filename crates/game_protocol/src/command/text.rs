//! Command replies as text, pure (no I/O): what the client's console shows and what the
//! dedicated server's operator console prints (step D5-6). A reply is a text key of the
//! server's (`game_server::commands`) and its arguments; here is only which text says it, the
//! words are the caller's `say` (ADR 0073: the client's language files, the engine's English
//! for the operator). A key it has no words for shows as `key: arg, arg`, so a newer server
//! (or a mod's command) is still readable.
//!
//! Every byte range a reply carries is sliced with `str::get` (never indexed): on the client
//! it comes from the network, and a range off a character boundary or past the end shows no
//! mark.

use std::fmt::{self, Display};

use super::{BoundedText, CommandFailure, ReplyText};

/// The words of a reply. `say`: a text's key and its arguments, worded.
pub fn reply_text(reply: &ReplyText, say: impl Fn(&str, &[&dyn Display]) -> String) -> String {
    let args: Vec<&str> = reply
        .args
        .as_slice()
        .iter()
        .map(BoundedText::as_str)
        .collect();
    match (reply.key.as_str(), args.as_slice()) {
        ("mossholm.help.list", []) => say("mossholm.help.none", &[]),
        // The names come packed in groups (`help, whoami`), each group one argument.
        ("mossholm.help.list", names) => say("mossholm.help.list", &[&names.join(", ")]),
        ("mossholm.whoami", [role, ""]) => say("mossholm.whoami.no_player", &[role]),
        ("mossholm.whoami", [role, player]) => say("mossholm.whoami.player", &[role, player]),
        ("mossholm.target.offline", []) => say("mossholm.target.offline.unnamed", &[]),
        (key, args) => {
            let args: Vec<&dyn Display> = args.iter().map(|arg| arg as &dyn Display).collect();
            say(key, &args)
        }
    }
}

/// Why a command failed, worded by `say` as [`reply_text`].
pub fn failure_text(
    failure: &CommandFailure,
    say: impl Fn(&str, &[&dyn Display]) -> String,
) -> String {
    match failure {
        CommandFailure::Empty => say("mossholm.command.empty", &[]),
        CommandFailure::TooLong { max } => say("mossholm.command.too_long", &[max]),
        CommandFailure::TooManyTokens => say("mossholm.command.too_many_arguments", &[]),
        CommandFailure::UnterminatedQuote => say("mossholm.command.open_quote", &[]),
        CommandFailure::UnknownCommand => say("mossholm.command.unknown", &[]),
        CommandFailure::MissingArgument(name) => {
            say("mossholm.command.missing_argument", &[&name.as_str()])
        }
        CommandFailure::UnexpectedArgument => say("mossholm.command.unexpected_argument", &[]),
        CommandFailure::NotAnInteger => say("mossholm.command.not_a_number", &[]),
        CommandFailure::OutOfRange { min, max } => {
            say("mossholm.command.out_of_range", &[min, max])
        }
        CommandFailure::NotAChoice => say("mossholm.command.not_a_choice", &[]),
        CommandFailure::Refused(reply) => reply_text(reply, say),
        CommandFailure::RateLimited => say("mossholm.command.too_fast", &[]),
    }
}

/// A line (as sent, without its `/`) cut around its failing part `start..end`, in bytes.
/// Shown as `/tp 1 [two]`, or `/tp 1<--[HERE]` for an empty part (something missing there).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MarkedLine<'a> {
    pub before: &'a str,
    pub failing: &'a str,
    pub after: &'a str,
}

impl<'a> MarkedLine<'a> {
    /// `None` when `start..end` is not a range of `line` on character boundaries
    /// (`str::get`; also when `start > end`).
    pub fn new(line: &'a str, start: u16, end: u16) -> Option<Self> {
        let (start, end) = (usize::from(start), usize::from(end));
        Some(Self {
            before: line.get(..start)?,
            failing: line.get(start..end)?,
            after: line.get(end..)?,
        })
    }

    /// The failing part with its mark: `[two]`, or `<--[HERE]` when it is empty.
    pub fn mark(&self) -> String {
        if self.failing.is_empty() {
            "<--[HERE]".to_owned()
        } else {
            format!("[{}]", self.failing)
        }
    }
}

impl Display for MarkedLine<'_> {
    /// The whole line with its `/` and its mark: `/tp 1 [two] 3`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "/{}{}{}", self.before, self.mark(), self.after)
    }
}

/// `text` with its hidden characters shown as spaces ([`crate::is_hidden`]: line breaks, tabs,
/// escapes, and the invisible ones that reorder or hide what follows): a reply is the server's
/// text (a mod's, later), and a log or terminal line stays one line that cannot drive the
/// terminal nor read as another.
pub fn printable(text: &str) -> String {
    text.chars()
        .map(|c| if crate::is_hidden(c) { ' ' } else { c })
        .collect()
}

#[cfg(test)]
mod tests;
