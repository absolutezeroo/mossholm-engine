//! The console's text, pure: the line typed made ready to send ([`prepare_line`]), and the
//! server's replies turned into log lines ([`outcome_lines`]). Which text says a reply, and the
//! cut around a failing part, are `game_protocol`'s ([`MarkedLine`]; step D5-6: the dedicated
//! server's operator console answers alike), its words the player's ([`Texts`]).
//!
//! Every byte range the server sends is sliced with `str::get` (never indexed): it comes from
//! the network, and a range off a character boundary or past the end shows no mark.

use game_protocol::{
    CommandFailure, CommandLine, CommandOutcome, MAX_COMMAND_LINE_BYTES, MarkedLine, ReplyText,
    printable,
};

use crate::texts::Texts;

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
            text: printable(text),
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
pub fn too_long_line(bytes: usize, texts: &Texts) -> LogLine {
    LogLine::one(
        Tone::Error,
        &texts.say(
            "mossholm.console.too_long",
            &[&bytes, &MAX_COMMAND_LINE_BYTES],
        ),
    )
}

pub fn reply_text(reply: &ReplyText, texts: &Texts) -> String {
    game_protocol::reply_text(reply, |key, args| texts.say(key, args))
}

pub fn failure_text(failure: &CommandFailure, texts: &Texts) -> String {
    game_protocol::failure_text(failure, |key, args| texts.say(key, args))
}

/// `line` (as sent, without its `/`) with `start..end` marked: `/tp 1 [two]`, or
/// `/tp 1<--[HERE]` for an empty range (something missing there). `None` when the range is
/// not one of `line` on character boundaries ([`MarkedLine::new`] slices with `str::get`).
pub fn marked_line(line: &str, start: u16, end: u16) -> Option<LogLine> {
    let marked = MarkedLine::new(line, start, end)?;
    Some(LogLine::new(vec![
        Segment::new(Tone::Echo, &format!("/{}", marked.before)),
        Segment::new(Tone::Mark, &marked.mark()),
        Segment::new(Tone::Echo, marked.after),
    ]))
}

/// The log lines of a reply. `sent`: the line of the request it answers (without its `/`),
/// `None` when no request of this session has its id: a failure then shows no mark.
pub fn outcome_lines(sent: Option<&str>, outcome: &CommandOutcome, texts: &Texts) -> Vec<LogLine> {
    match outcome {
        CommandOutcome::Done(reply) => vec![LogLine::one(Tone::Reply, &reply_text(reply, texts))],
        CommandOutcome::Failed {
            failure,
            start,
            end,
        } => {
            let mut lines = vec![LogLine::one(Tone::Error, &failure_text(failure, texts))];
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
