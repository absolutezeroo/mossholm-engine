//! `commander` walks straight ahead and runs one command every `interval_ticks`: what the
//! command costs the server, or what it starts, under load. Where it walks, a command that acts
//! where the player stands acts in new chunks all the time.
//!
//! It waits until the server lists the command among those it may run: before that, each try
//! would be a refusal, and a link refused too many times in a row is no longer answered.

use std::ops::RangeInclusive;

use game_content::config::Template;
use game_protocol::CommandLine;
use serde::{Deserialize, Serialize};

use super::spread::straight_ahead;
use super::{Act, BotRng, Check, Decide, IntentKind, Params, Seen, Start};

const INTERVAL_TICKS_RANGE: RangeInclusive<u32> = 10..=3_600;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CommanderParams {
    /// The command, without its `/`.
    pub line: String,
    pub interval_ticks: u32,
    pub walks: bool,
    /// Capabilities the command needs that a player does not have.
    pub needs: Vec<String>,
}

impl Default for CommanderParams {
    fn default() -> Self {
        Self {
            line: "whoami".to_owned(),
            interval_ticks: 60,
            walks: true,
            needs: Vec::new(),
        }
    }
}

impl Params for CommanderParams {
    fn check(&self, check: &mut Check<'_>) {
        let name = name_of(&self.line);
        if name.is_empty() || name.starts_with('/') || CommandLine::new(&self.line).is_none() {
            check.refuse("line", "a command, without its `/`, that fits the protocol");
        }
        check.range("interval_ticks", self.interval_ticks, INTERVAL_TICKS_RANGE);
        // They are typed on the server's console: one word each.
        let word = |need: &String| {
            !need.is_empty()
                && need
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "._:-".contains(c))
        };
        if !self.needs.iter().all(word) {
            check.refuse("needs", "capabilities, each one word");
        }
    }

    fn describe(&self, template: Template) -> Template {
        template
            .field("line", "The command, without its `/`.", &self.line)
            .field(
                "interval_ticks",
                &format!(
                    "Ticks between two commands. Range: {} to {}.",
                    INTERVAL_TICKS_RANGE.start(),
                    INTERVAL_TICKS_RANGE.end()
                ),
                &self.interval_ticks,
            )
            .field(
                "walks",
                "Walks straight ahead, or stands still.",
                &self.walks,
            )
            .field(
                "needs",
                "Capabilities the command needs that a player does not have. `cargo xtask\n\
                 load-test` gives them to these bots alone, in a world that allows cheats; the\n\
                 bots wait for them.",
                &self.needs,
            )
    }

    fn needs(&self) -> &[String] {
        &self.needs
    }
}

/// The command's name in `line`.
fn name_of(line: &str) -> &str {
    line.split_whitespace().next().unwrap_or_default()
}

#[derive(Clone, Debug)]
pub struct Commander {
    line: CommandLine,
    heading: Option<u16>,
    interval: u64,
    first: u64,
}

impl Decide for Commander {
    type Params = CommanderParams;

    fn new(start: &Start, params: &CommanderParams) -> Self {
        let interval = u64::from(params.interval_ticks).max(IntentKind::Command.interval_ticks());
        Self {
            line: CommandLine::truncated(&params.line),
            heading: params.walks.then_some(start.heading),
            interval,
            first: start.first(interval),
        }
    }

    fn decide(&mut self, seen: &Seen<'_>, _: &mut BotRng, act: &mut Act<'_>) {
        if let Some(heading) = self.heading {
            act.input = straight_ahead(heading, seen.tick);
        }
        // By the clock and not from the last command: bots given their right in the same tick
        // still do not all speak in the same one.
        if seen.tick % self.interval == self.first && seen.may_run(name_of(self.line.as_str())) {
            act.command(self.line.clone());
        }
    }
}
