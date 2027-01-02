//! `traveller` goes to a realm and back, again and again (ADR 0109), walking about in both, and digging there if it is asked to: what
//! a passage costs the server, with the land it opens and the streams it begins anew. By a command that makes a realm of its own, it
//! has one made and ended each time.
//!
//! As a `commander`, it waits until the server lists the commands among those it may run.

use std::ops::RangeInclusive;

use game_content::config::Template;
use game_protocol::{CommandLine, Edit};
use game_voxel::BlockPos;
use serde::{Deserialize, Serialize};

use super::params::command_name;
use super::walk::Walk;
use super::{Act, BotRng, Check, Decide, Params, Seen, Start};

/// At the shortest, the land is hardly loaded when it leaves it.
const STAYS_TICKS_RANGE: RangeInclusive<u32> = 60..=36_000;
const DIGS_RANGE: RangeInclusive<u32> = 0..=64;
/// Ticks between two blocks it breaks.
const DIGS_EVERY: u64 = 30;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TravellerParams {
    pub goes: String,
    pub comes_back: String,
    pub stays_ticks: u32,
    pub digs: u32,
    /// The capability `/realm` asks for.
    pub needs: Vec<String>,
}

impl Default for TravellerParams {
    fn default() -> Self {
        Self {
            goes: "realm examples_realms:arena".to_owned(),
            comes_back: "realm back".to_owned(),
            stays_ticks: 900,
            digs: 0,
            needs: vec!["mossholm.realm".to_owned()],
        }
    }
}

impl Params for TravellerParams {
    fn check(&self, check: &mut Check<'_>) {
        check.command("goes", &self.goes);
        check.command("comes_back", &self.comes_back);
        check.range("stays_ticks", self.stays_ticks, STAYS_TICKS_RANGE);
        check.range("digs", self.digs, DIGS_RANGE);
        check.capabilities("needs", &self.needs);
    }

    fn describe(&self, template: Template) -> Template {
        template
            .field(
                "goes",
                "The command that leads it there, of a pack of the run's world (`packs`).",
                &self.goes,
            )
            .field(
                "comes_back",
                "The one that leads it back, or has the realm end.",
                &self.comes_back,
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
                "digs",
                &format!(
                    "Blocks it breaks under its feet each time it is there. Range: {} to {}.",
                    DIGS_RANGE.start(),
                    DIGS_RANGE.end()
                ),
                &self.digs,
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

#[derive(Clone, Debug)]
pub struct Traveller {
    there: CommandLine,
    back: CommandLine,
    walk: Walk,
    stays: u64,
    first: u64,
    /// It asked to go there, and not yet to come back.
    gone: bool,
    digs: u32,
    /// The blocks it breaks yet before it comes back, and when the next.
    left: u32,
    next: u64,
}

impl Decide for Traveller {
    type Params = TravellerParams;

    fn new(start: &Start, params: &TravellerParams) -> Self {
        let stays = u64::from(params.stays_ticks);
        Self {
            there: CommandLine::truncated(&params.goes),
            back: CommandLine::truncated(&params.comes_back),
            walk: Walk::new(start.heading),
            stays,
            first: start.first(stays),
            gone: false,
            digs: params.digs,
            left: 0,
            next: 0,
        }
    }

    fn decide(&mut self, seen: &Seen<'_>, rng: &mut BotRng, act: &mut Act<'_>) {
        act.input = self.walk.input(seen, rng);
        let line = if self.gone { &self.back } else { &self.there };
        if seen.tick % self.stays == self.first && seen.may_run(command_name(line.as_str())) {
            act.command(line.clone());
            self.gone = !self.gone;
            self.left = if self.gone { self.digs } else { 0 };
            // Once the land is there.
            self.next = seen.tick + self.stays / 4;
        }
        if self.left > 0
            && seen.tick >= self.next
            && let Some(feet) = seen.feet
        {
            let below = BlockPos::new(feet.x, feet.y - 1, feet.z);
            if act.edit(Edit::Break { block: below }).is_some() {
                self.left -= 1;
                self.next = seen.tick + DIGS_EVERY;
            }
        }
    }
}
