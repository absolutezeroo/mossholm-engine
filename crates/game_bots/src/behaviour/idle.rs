//! `idle` stands still: the cost of a connected player that does nothing.

use super::{Act, BotRng, Decide, Seen, Start};

#[derive(Clone, Debug)]
pub struct Idle;

impl Decide for Idle {
    type Params = ();

    fn new(_: &Start, (): &()) -> Self {
        Self
    }

    fn decide(&mut self, _: &Seen<'_>, _: &mut BotRng, _: &mut Act<'_>) {}
}
