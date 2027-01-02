//! `commander` walks away as `spread` does and runs one command every `interval_ticks`: what the
//! command costs the server, or what it starts, under load. Where it walks, a command that acts
//! where the player stands acts in new chunks all the time.
//!
//! It waits until the server lists the command among those it may run: before that, each try
//! would be a refusal, and a link refused too many times in a row is no longer answered.

use std::ops::RangeInclusive;

use game_content::config::Template;
use game_protocol::CommandLine;
use serde::{Deserialize, Serialize};

use super::params::command_name;
use super::walk::Walk;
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
        check.command("line", &self.line);
        check.range("interval_ticks", self.interval_ticks, INTERVAL_TICKS_RANGE);
        check.capabilities("needs", &self.needs);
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
                "Walks away, around what stops it, or stands still.",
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

#[derive(Clone, Debug)]
pub struct Commander {
    line: CommandLine,
    walk: Option<Walk>,
    interval: u64,
    first: u64,
}

impl Decide for Commander {
    type Params = CommanderParams;

    fn new(start: &Start, params: &CommanderParams) -> Self {
        let interval = u64::from(params.interval_ticks).max(IntentKind::Command.interval_ticks());
        Self {
            line: CommandLine::truncated(&params.line),
            walk: params.walks.then(|| Walk::new(start.heading)),
            interval,
            first: start.first(interval),
        }
    }

    fn decide(&mut self, seen: &Seen<'_>, rng: &mut BotRng, act: &mut Act<'_>) {
        if let Some(walk) = &mut self.walk {
            act.input = walk.input(seen, rng);
        }
        // By the clock and not from the last command: bots given their right in the same tick
        // still do not all speak in the same one.
        if seen.tick % self.interval == self.first && seen.may_run(command_name(self.line.as_str()))
        {
            act.command(self.line.clone());
        }
    }
}
