//! The dedicated server's operator console (ADR 0031 "Owner and bootstrap"): the
//! lines typed on its stdin run as the owner, through the same parser, registry and handlers
//! as the players' commands, the issuer being [`Issuer::Console`] (rules: the console acts on
//! anyone; the owner is changed only from the console or the configuration).
//!
//! - A thread named [`CONSOLE_THREAD_NAME`] ([`start_operator_console`], called by the
//!   dedicated server's `main.rs` only, never the `game` binary's integrated server) reads
//!   stdin with [`read_line_bounded`]: a line past the bound is read through and dropped, its
//!   bytes never kept (a giant line without a newline grows nothing), and sent as
//!   [`ConsoleInput::TooLong`]; `\r\n` ends a line as `\n` does; one leading `/` is optional
//!   ([`console_line`]); blank lines are skipped. The lines go through a bounded channel
//!   ([`CONSOLE_QUEUE_LINES`]): a full one makes the thread wait, so the operator's typing
//!   never piles up. At the end of input (a server started without a terminal: systemd's
//!   `/dev/null`, a closed pipe) or a read error the thread ends quietly (`debug`). It is never
//!   joined: blocked on stdin, it would hold the exit; the process ends it.
//! - The tick side is [`OperatorConsole`], a resource drained by `dispatch_commands` after the
//!   players' lines (so only while the server runs, never while it stops: that system is
//!   `run_if(shutdown::running)`), at most [`CONSOLE_LINES_PER_TICK`] lines per tick, each run
//!   with the owner's rights (`ServerRights::rights_of(LocalHost)`). No rate limit: the
//!   operator is local and trusted, only the lines per tick are bounded.
//! - Answers go to the operator's output (stdout in the binary) as the engine's English
//!   (`game_content::lang::built_in`; a pack's own reply shows its key), control characters
//!   shown as spaces; write errors are ignored (a closed console refuses writes). Only the
//!   operator's commands write there, so the tick writes nothing unless someone typed.
//! - Audit: each console command is logged at `info` by `commands::run_as` (`issuer =
//!   "console"`, the command's name, whether it worked), never the line.

use std::fmt::Display;
use std::io::{self, BufRead, Write};

use async_channel::{Receiver, Sender};
use bevy::log::{debug, warn};
use bevy::prelude::*;
use game_content::lang::{FALLBACK_LANGUAGE, built_in as built_in_english};
use game_persistence::IdentityProvider;
use game_protocol::{CommandOutcome, MarkedLine, failure_text, printable, reply_text};

use super::{Issuer, ServerRights, run_as};

/// Name of the thread that reads the operator's stdin.
pub const CONSOLE_THREAD_NAME: &str = "operator-console";
/// Lines (or refusals) the reader may hold for the tick; past it the reader waits.
pub const CONSOLE_QUEUE_LINES: usize = 16;
/// The most console lines run per tick (a pasted block runs over a few ticks). Not a setting:
/// it bounds the tick's work for one local operator, nothing a server owner tunes.
pub const CONSOLE_LINES_PER_TICK: usize = 4;

/// What the reader thread hands the tick.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ConsoleInput {
    /// A line to run, without its leading `/`.
    Line(String),
    /// A line past the bound, dropped and never run: its length in bytes.
    TooLong { bytes: usize },
    /// A line that is not UTF-8.
    NotUtf8,
}

/// One line read by [`read_line_bounded`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ReadLine {
    /// A whole line, without its `\n` or `\r\n` (the last one may lack it).
    Line(String),
    /// Past the bound: read through to its end and dropped. Its length in bytes.
    TooLong { bytes: usize },
    /// Not UTF-8.
    NotUtf8,
    /// The end of the input: nothing more will come.
    End,
}

/// Reads one line of at most `max_bytes` bytes (its `\r\n` or `\n` not counted). `kept` is the
/// line's buffer, reused across calls: it never holds more than `max_bytes + 1` bytes, so a
/// longer line, newline or not, costs reading time and no memory. `Interrupted` reads are
/// retried; other errors are returned.
pub fn read_line_bounded(
    reader: &mut impl BufRead,
    max_bytes: usize,
    kept: &mut Vec<u8>,
) -> io::Result<ReadLine> {
    kept.clear();
    let mut total: usize = 0;
    let mut read_any = false;
    // The line's last byte, kept or not: a `\r` there is its `\r\n`'s.
    let mut last: Option<u8> = None;
    loop {
        let available = match reader.fill_buf() {
            Ok(available) => available,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        if available.is_empty() {
            if !read_any {
                return Ok(ReadLine::End);
            }
            // A last line without its newline.
            break;
        }
        read_any = true;
        let newline = available.iter().position(|&byte| byte == b'\n');
        let part = match newline {
            Some(at) => available.get(..at).unwrap_or(available),
            None => available,
        };
        // One byte past the bound: room for the `\r` of a `\r\n`.
        let room = max_bytes.saturating_add(1).saturating_sub(kept.len());
        kept.extend(part.iter().take(room));
        total = total.saturating_add(part.len());
        if let Some(&byte) = part.last() {
            last = Some(byte);
        }
        let used = part.len() + usize::from(newline.is_some());
        reader.consume(used);
        if newline.is_some() {
            break;
        }
    }
    if last == Some(b'\r') {
        total = total.saturating_sub(1);
        // Drops the `\r` when it was kept (a line within the bound); a no-op otherwise.
        kept.truncate(total);
    }
    if total > max_bytes {
        return Ok(ReadLine::TooLong { bytes: total });
    }
    Ok(match std::str::from_utf8(kept) {
        Ok(line) => ReadLine::Line(line.to_owned()),
        Err(_) => ReadLine::NotUtf8,
    })
}

/// The command in a typed line: trimmed, one leading `/` removed (optional, as in the
/// client's console); `None` for a blank line.
pub fn console_line(typed: &str) -> Option<&str> {
    let line = typed.trim();
    let line = line.strip_prefix('/').unwrap_or(line);
    (!line.trim().is_empty()).then_some(line)
}

/// Reads `reader` line by line into `lines` until the end of the input, a read error or the
/// tick's side gone (the server stopped). `max_bytes` bounds a line as typed (its `/`
/// included). Blocking: the reader thread's body.
pub fn read_console(reader: &mut impl BufRead, max_bytes: usize, lines: &Sender<ConsoleInput>) {
    let mut kept = Vec::new();
    loop {
        let input = match read_line_bounded(reader, max_bytes, &mut kept) {
            Ok(ReadLine::Line(typed)) => match console_line(&typed) {
                Some(line) => ConsoleInput::Line(line.to_owned()),
                None => continue,
            },
            Ok(ReadLine::TooLong { bytes }) => ConsoleInput::TooLong { bytes },
            Ok(ReadLine::NotUtf8) => ConsoleInput::NotUtf8,
            Ok(ReadLine::End) => {
                debug!("operator console: end of input, no more commands from it");
                return;
            }
            Err(error) => {
                debug!(%error, "operator console: input unreadable, no more commands from it");
                return;
            }
        };
        if lines.send_blocking(input).is_err() {
            // The server is gone.
            return;
        }
    }
}

/// The channel between the reader and the tick, bounded by [`CONSOLE_QUEUE_LINES`].
pub fn console_channel() -> (Sender<ConsoleInput>, Receiver<ConsoleInput>) {
    async_channel::bounded(CONSOLE_QUEUE_LINES)
}

/// The operator console's tick side: the lines read, and where its answers go.
#[derive(Resource)]
pub struct OperatorConsole {
    lines: Receiver<ConsoleInput>,
    output: Box<dyn Write + Send + Sync>,
}

impl OperatorConsole {
    /// Lines from `lines` (the receiver of [`console_channel`]), answers to `output`.
    pub fn new(lines: Receiver<ConsoleInput>, output: Box<dyn Write + Send + Sync>) -> Self {
        Self { lines, output }
    }

    /// Writes `answer`, one line each, control characters shown as spaces; errors ignored (a
    /// closed console refuses writes, and the operator's answer is not worth a failure).
    fn say(&mut self, answer: &[String]) {
        for line in answer {
            let _ = writeln!(self.output, "{}", printable(line));
        }
        let _ = self.output.flush();
    }
}

/// Starts the [`CONSOLE_THREAD_NAME`] thread on stdin and returns the resource to insert:
/// answers on stdout. `max_bytes` is the command bound (`CommandLimits::max_bytes`); a line
/// may have one byte more, its optional `/`. The thread is detached (see the module doc).
pub fn start_operator_console(max_bytes: usize) -> io::Result<OperatorConsole> {
    let (sender, receiver) = console_channel();
    let bound = max_bytes.saturating_add(1);
    std::thread::Builder::new()
        .name(CONSOLE_THREAD_NAME.to_owned())
        .spawn(move || read_console(&mut io::stdin().lock(), bound, &sender))?;
    Ok(OperatorConsole::new(receiver, Box::new(io::stdout())))
}

fn english(key: &str, args: &[&dyn Display]) -> String {
    built_in_english().say(FALLBACK_LANGUAGE, key, args)
}

/// The answer to `line` (as run, without its `/`): the reply, or the failure and the line
/// with its failing part marked.
pub fn answer_lines(line: &str, outcome: &CommandOutcome) -> Vec<String> {
    match outcome {
        CommandOutcome::Done(reply) => vec![reply_text(reply, english)],
        CommandOutcome::Failed {
            failure,
            start,
            end,
        } => {
            let mut lines = vec![failure_text(failure, english)];
            if !line.is_empty()
                && let Some(marked) = MarkedLine::new(line, *start, *end)
            {
                lines.push(marked.to_string());
            }
            lines
        }
    }
}

/// Runs at most [`CONSOLE_LINES_PER_TICK`] console lines as the owner and answers each
/// (called by `dispatch_commands`, after the players' lines). Nothing without an
/// [`OperatorConsole`] (the integrated server, tests).
pub(super) fn run_console_lines(world: &mut World, max_bytes: usize) {
    let Some(console) = world.get_resource::<OperatorConsole>() else {
        return;
    };
    let inputs: Vec<ConsoleInput> = std::iter::from_fn(|| console.lines.try_recv().ok())
        .take(CONSOLE_LINES_PER_TICK)
        .collect();
    if inputs.is_empty() {
        return;
    }
    let Some(rights) = world
        .get_resource::<ServerRights>()
        .map(|server| server.rights_of(IdentityProvider::LocalHost))
    else {
        warn!(
            lines = inputs.len(),
            "operator console: no rights table, nothing run"
        );
        return;
    };
    for input in inputs {
        let answer = match input {
            ConsoleInput::Line(line) => {
                let outcome = run_as(world, Issuer::Console, &rights, &line, max_bytes);
                answer_lines(&line, &outcome)
            }
            ConsoleInput::TooLong { bytes } => vec![format!(
                "Too long: {bytes} bytes, at most {max_bytes}. Nothing was run."
            )],
            ConsoleInput::NotUtf8 => vec!["Not UTF-8 text. Nothing was run.".to_owned()],
        };
        if let Some(mut console) = world.get_resource_mut::<OperatorConsole>() {
            console.say(&answer);
        }
    }
}

#[cfg(test)]
mod tests;
