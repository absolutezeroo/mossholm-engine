//! `spread` goes away in one direction, sprinting, around what stops it ([`Walk`]): it keeps
//! reaching new chunks, the worst case for streaming, generation and saves.

use super::walk::Walk;
use super::{Act, BotRng, Decide, Seen, Start};

#[derive(Clone, Debug)]
pub struct Spread {
    walk: Walk,
}

impl Decide for Spread {
    type Params = ();

    fn new(start: &Start, (): &()) -> Self {
        Self {
            walk: Walk::new(start.heading),
        }
    }

    fn decide(&mut self, seen: &Seen<'_>, rng: &mut BotRng, act: &mut Act<'_>) {
        act.input = self.walk.input(seen, rng);
    }
}
