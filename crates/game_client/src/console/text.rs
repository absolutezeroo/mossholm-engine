//! The console's text, pure: the line typed made ready to send ([`prepare_line`]), and the
//! server's replies turned into English log lines ([`outcome_lines`]). Message keys are the
//! server's (`game_server::commands::builtin`); a key this client does not know is shown as
//! `key: arg, arg`, so a newer server (or a mod's command) is still readable. Translation by
//! key comes later (ADR 0031).
//!
//! Every byte range the server sends is sliced with `str::get` (never indexed): it comes from
//! the network, and a range off a character boundary or past the end shows no mark.

use game_protocol::{
    BoundedText, CommandFailure, CommandLine, CommandOutcome, MAX_COMMAND_LINE_BYTES, ReplyText,
};

/// What a log segment is, which picks its colour.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tone {
    /// A line the player sent, echoed.
    Echo,
    /// A successful reply.
    Reply,
    /// Why a command failed.
    Error,
    /// The failing part of a line sent.
    Mark,
}

/// A run of text of one tone.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Segment {
    pub tone: Tone,
    pub text: String,
}

impl Segment {
    /// `text` with its control characters (line breaks, tabs...) shown as spaces: a reply is
    /// the server's text, and a log line stays one line.
    pub fn new(tone: Tone, text: &str) -> Self {
        Self {
            tone,
            text: text
                .chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect(),
        }
    }
}

/// One line of the console's log.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct LogLine(Vec<Segment>);

impl LogLine {
    /// The segments, empty ones left out.
    pub fn new(segments: Vec<Segment>) -> Self {
        Self(
            segments
                .into_iter()
                .filter(|segment| !segment.text.is_empty())
                .collect(),
        )
    }

    /// A line of one tone.
    pub fn one(tone: Tone, text: &str) -> Self {
        Self::new(vec![Segment::new(tone, text)])
    }

    pub fn segments(&self) -> &[Segment] {
        &self.0
    }

    /// The text without its tones.
    #[cfg(test)]
    pub fn plain(&self) -> String {
        self.0.iter().map(|segment| segment.text.as_str()).collect()
    }
}

/// The line typed, read when Enter is pressed.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Prepared {
    /// Nothing to send (an empty line, or only `/` and spaces): nothing happens.
    Nothing,
    /// Over the wire's bound once its `/` is removed: refused here, never sent.
    TooLong { bytes: usize },
    /// The line to send, without its leading `/`.
    Ready(CommandLine),
}

/// `typed` without one leading `/` (the player may type it or not), checked against the
/// wire's bound in bytes ([`MAX_COMMAND_LINE_BYTES`]; the field counts characters).
pub fn prepare_line(typed: &str) -> Prepared {
    let line = typed.strip_prefix('/').unwrap_or(typed);
    if line.trim().is_empty() {
        return Prepared::Nothing;
    }
    match CommandLine::new(line) {
        Some(line) => Prepared::Ready(line),
        None => Prepared::TooLong { bytes: line.len() },
    }
}

/// The line sent, as the log shows it (with its `/`).
pub fn echo_line(line: &str) -> LogLine {
    LogLine::one(Tone::Echo, &format!("/{line}"))
}

/// Why a line was not sent.
pub fn too_long_line(bytes: usize) -> LogLine {
    LogLine::one(
        Tone::Error,
        &format!(
            "Too long to send: {bytes} bytes, at most {MAX_COMMAND_LINE_BYTES}. Nothing was sent."
        ),
    )
}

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
        // Roles and grants (step D5-5c1).
        ("core.role.set", [player, role]) => format!("Player {player} is now {role}."),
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

/// `line` (as sent, without its `/`) with `start..end` marked: `/tp 1 [two]`, or
/// `/tp 1<--[HERE]` for an empty range (something missing there). `None` when the range is
/// not one of `line` on character boundaries (`str::get`).
pub fn marked_line(line: &str, start: u16, end: u16) -> Option<LogLine> {
    let (start, end) = (usize::from(start), usize::from(end));
    let before = line.get(..start)?;
    // `None` too when `start > end`.
    let failing = line.get(start..end)?;
    let after = line.get(end..)?;
    let mark = if failing.is_empty() {
        "<--[HERE]".to_owned()
    } else {
        format!("[{failing}]")
    };
    Some(LogLine::new(vec![
        Segment::new(Tone::Echo, &format!("/{before}")),
        Segment::new(Tone::Mark, &mark),
        Segment::new(Tone::Echo, after),
    ]))
}

/// The log lines of a reply. `sent`: the line of the request it answers (without its `/`),
/// `None` when no request of this session has its id: a failure then shows no mark.
pub fn outcome_lines(sent: Option<&str>, outcome: &CommandOutcome) -> Vec<LogLine> {
    match outcome {
        CommandOutcome::Done(reply) => vec![LogLine::one(Tone::Reply, &reply_text(reply))],
        CommandOutcome::Failed {
            failure,
            start,
            end,
        } => {
            let mut lines = vec![LogLine::one(Tone::Error, &failure_text(failure))];
            if let Some(marked) = sent
                .filter(|line| !line.is_empty())
                .and_then(|line| marked_line(line, *start, *end))
            {
                lines.push(marked);
            }
            lines
        }
    }
}
