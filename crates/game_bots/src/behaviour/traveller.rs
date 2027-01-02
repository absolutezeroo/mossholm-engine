//! `traveller` goes to a realm and back, again and again (ADR 0109), walking about in both: what a passage costs the server,
//! with the land it opens and the streams it begins anew.
//!
//! As a `commander`, it waits until the server lists the command among those it may run.

use std::ops::RangeInclusive;

use game_content::config::Template;
use game_protocol::CommandLine;
use serde::{Deserialize, Serialize};

use super::walk::Walk;
use super::{Act, BotRng, Check, Decide, Params, Seen, Start};

/// The command it goes by.
const COMMAND: &str = "realm";
/// At the shortest, the land is hardly loaded when it leaves it.
const STAYS_TICKS_RANGE: RangeInclusive<u32> = 60..=36_000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TravellerParams {
    pub realm: String,
    pub stays_ticks: u32,
    /// The capability `/realm` asks for.
    pub needs: Vec<String>,
}

impl Default for TravellerParams {
    fn default() -> Self {
        Self {
            realm: "examples_realms:arena".to_owned(),
            stays_ticks: 900,
            needs: vec!["mossholm.realm".to_owned()],
        }
    }
}

impl Params for TravellerParams {
    fn check(&self, check: &mut Check<'_>) {
        let one_word = !self.realm.is_empty() && !self.realm.contains(char::is_whitespace);
        if !one_word || there(&self.realm).is_none() {
            check.refuse("realm", "the name of a realm, `pack:name`");
        }
        check.range("stays_ticks", self.stays_ticks, STAYS_TICKS_RANGE);
        if self
            .needs
            .iter()
            .any(|need| need.contains(char::is_whitespace))
        {
            check.refuse("needs", "capabilities, each one word");
        }
    }

    fn describe(&self, template: Template) -> Template {
        template
            .field(
                "realm",
                "The realm it goes to, of a pack of the run's world.",
                &self.realm,
            )
            .field(
                "stays_ticks",
                &format!(
                    "Ticks between two passages. Range: {} to {}.",
                    STAYS_TICKS_RANGE.start(),
                    STAYS_TICKS_RANGE.end()
                ),
                &self.stays_ticks,
            )
            .field(
                "needs",
                "Capabilities it is given, as a commander's.",
                &self.needs,
            )
    }

    fn needs(&self) -> &[String] {
        &self.needs
    }
}

/// What it types to go to `realm`, if the protocol has room for it.
fn there(realm: &str) -> Option<CommandLine> {
    CommandLine::new(&format!("{COMMAND} {realm}"))
}

#[derive(Clone, Debug)]
pub struct Traveller {
    there: CommandLine,
    back: CommandLine,
    walk: Walk,
    stays: u64,
    first: u64,
    /// It asked to go there, and not yet to come back.
    gone: bool,
}

impl Decide for Traveller {
    type Params = TravellerParams;

    fn new(start: &Start, params: &TravellerParams) -> Self {
        let stays = u64::from(params.stays_ticks);
        Self {
            // Checked as the parameters are read.
            there: there(&params.realm).unwrap_or_else(|| CommandLine::truncated(COMMAND)),
            back: CommandLine::truncated("realm back"),
            walk: Walk::new(start.heading),
            stays,
            first: start.first(stays),
            gone: false,
        }
    }

    fn decide(&mut self, seen: &Seen<'_>, rng: &mut BotRng, act: &mut Act<'_>) {
        act.input = self.walk.input(seen, rng);
        if seen.tick % self.stays == self.first && seen.may_run(COMMAND) {
            self.gone = !self.gone;
            let line = if self.gone { &self.there } else { &self.back };
            act.command(line.clone());
        }
    }
}
