//! Command replies as English text, pure (no I/O): what the client's console shows and what
//! the dedicated server's operator console prints (step D5-6). Message keys are the server's
//! (`game_server::commands`); a key not known here is shown as `key: arg, arg`, so a newer
//! server (or a mod's command) is still readable. Translation by key comes later (ADR 0031).
//!
//! Every byte range a reply carries is sliced with `str::get` (never indexed): on the client
//! it comes from the network, and a range off a character boundary or past the end shows no
//! mark.

use std::fmt;

use super::{BoundedText, CommandFailure, ReplyText};

/// A reply's text in English: the built-in keys by name, any other as `key: arg, arg`.
pub fn reply_text(reply: &ReplyText) -> String {
    let args: Vec<&str> = reply
        .args
        .as_slice()
        .iter()
        .map(BoundedText::as_str)
        .collect();
    match (reply.key.as_str(), args.as_slice()) {
        ("core.help.list", []) => "You may run no command.".to_owned(),
        // The names come packed in groups (`help, whoami`), each group one argument.
        ("core.help.list", names) => format!("Commands: {}", names.join(", ")),
        ("core.help.command", [name, description]) => format!("/{name}: {description}"),
        // A command the player may not run reads the same (ADR 0031).
        ("core.help.unknown", [name]) => format!("Unknown command: /{name}"),
        ("core.whoami", [role, ""]) => format!("You are {role} (no player yet)."),
        ("core.whoami", [role, player]) => format!("You are {role}, player {player}."),
        // The dedicated server's operator console (step D5-6): no player, ever.
        ("core.whoami.console", [role]) => format!("You are the server console ({role})."),
        // Noclip (step D5-8b).
        ("core.noclip.on", []) => "Noclip on: fly through blocks.".to_owned(),
        ("core.noclip.off", []) => "Noclip off.".to_owned(),
        ("core.noclip.needs_fly", []) => "Noclip needs the right to fly.".to_owned(),
        ("core.noclip.no_player", []) => "Noclip needs a player: you have none.".to_owned(),
        // Roles and grants (step D5-5c1).
        ("core.role.set", [player, role]) => format!("Player {player} is now {role}."),
        // A LAN guest's session-only changes and /remember (step D5-5c2b).
        ("core.role.set.session", [player, role]) => {
            format!("Player {player} is now {role} for this session (/remember {player} keeps it).")
        }
        ("core.grant.done.session", [player, capability]) => format!(
            "Player {player} now holds {capability} for this session (/remember {player} keeps it)."
        ),
        ("core.remember.done", [player]) => {
            format!("Player {player}'s role and grants are kept after it leaves.")
        }
        ("core.remember.not_guest", [player]) => {
            format!("Player {player} is not a LAN guest: its changes are always kept.")
        }
        ("core.remember.already", [player]) => format!("Player {player} is already remembered."),
        ("core.remember.owner_only", []) => {
            "Only the world's owner chooses which guests are remembered.".to_owned()
        }
        ("core.remember.nothing", [player]) => {
            format!("Player {player} has no role nor grant to remember.")
        }
        ("core.role.unchanged", [player, role]) => format!("Player {player} is already {role}."),
        ("core.role.unknown", [role]) => format!("There is no role {role}."),
        ("core.grant.done", [player, capability]) => {
            format!("Player {player} now holds {capability}.")
        }
        ("core.grant.full", [player]) => format!("Player {player} holds too many grants."),
        ("core.revoke.done", [player, capability]) => {
            format!("Player {player} no longer holds {capability} as a grant.")
        }
        ("core.revoke.none", [player, capability]) => {
            format!("Player {player} was not granted {capability}.")
        }
        ("core.capability.unknown", [capability]) => {
            format!("There is no capability {capability}.")
        }
        ("core.target.offline", [player]) => format!("Player {player} is not online."),
        ("core.target.offline", []) => "That player is not online.".to_owned(),
        ("core.saves.halted", []) => {
            "The world cannot be saved right now: nothing was changed.".to_owned()
        }
        ("core.rule.role_not_below", []) => "That role ranks at or above your own.".to_owned(),
        ("core.rule.role_exceeds_actor", []) => {
            "That role gives rights you do not hold.".to_owned()
        }
        ("core.rule.not_held", []) => "You cannot grant a capability you do not hold.".to_owned(),
        ("core.rule.may_not_grant", []) => "You may not grant capabilities.".to_owned(),
        ("core.rule.may_not_assign", []) => "You may not assign roles.".to_owned(),
        ("core.rule.target_not_below", []) => "That player ranks at or above you.".to_owned(),
        ("core.rule.self_change", []) => "You cannot change your own rights.".to_owned(),
        ("core.rule.owner", []) => "The owner is changed only from the console.".to_owned(),
        ("core.rule.configured_admin", []) => {
            "That player is an admin by the server's configuration.".to_owned()
        }
        (key, []) => key.to_owned(),
        (key, args) => format!("{key}: {}", args.join(", ")),
    }
}

/// Why a command failed, in English.
pub fn failure_text(failure: &CommandFailure) -> String {
    match failure {
        CommandFailure::Empty => "Type a command (/help lists them).".to_owned(),
        CommandFailure::TooLong { max } => {
            format!("The command is too long (at most {max} bytes).")
        }
        CommandFailure::TooManyTokens => "Too many arguments.".to_owned(),
        CommandFailure::UnterminatedQuote => "A quote is not closed.".to_owned(),
        CommandFailure::UnknownCommand => "Unknown command (/help lists them).".to_owned(),
        CommandFailure::MissingArgument(name) => {
            format!("Missing argument: {}.", name.as_str())
        }
        CommandFailure::UnexpectedArgument => "Unexpected argument.".to_owned(),
        CommandFailure::NotAnInteger => "Expected a whole number.".to_owned(),
        CommandFailure::OutOfRange { min, max } => {
            format!("Out of range: from {min} to {max}.")
        }
        CommandFailure::NotAChoice => "Not one of the accepted values.".to_owned(),
        CommandFailure::Refused(reply) => reply_text(reply),
        CommandFailure::RateLimited => "Too many commands: wait a moment.".to_owned(),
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

impl fmt::Display for MarkedLine<'_> {
    /// The whole line with its `/` and its mark: `/tp 1 [two] 3`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "/{}{}{}", self.before, self.mark(), self.after)
    }
}

/// `text` with its control characters (line breaks, tabs, escapes...) shown as spaces: a
/// reply is the server's text (a mod's, later), and a log or terminal line stays one line
/// that cannot drive the terminal.
pub fn printable(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

#[cfg(test)]
mod tests;
