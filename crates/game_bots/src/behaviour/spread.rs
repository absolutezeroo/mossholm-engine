//! `spread` walks straight in one direction, sprinting and jumping over steps: it keeps
//! reaching new chunks, the worst case for streaming, generation and saves.

use game_protocol::MoveInput;

use super::{Act, BotRng, Decide, Seen, Start};

#[derive(Clone, Debug)]
pub struct Spread {
    heading: u16,
}

impl Decide for Spread {
    type Params = ();

    fn new(start: &Start, (): &()) -> Self {
        Self {
            heading: start.heading,
        }
    }

    fn decide(&mut self, seen: &Seen<'_>, _: &mut BotRng, act: &mut Act<'_>) {
        // A jump every second gets it over a one-block step.
        let jump = if seen.tick.is_multiple_of(30) {
            MoveInput::JUMP
        } else {
            0
        };
        act.input = MoveInput {
            yaw: self.heading,
            buttons: MoveInput::FORWARD | MoveInput::SPRINT | jump,
            ..MoveInput::default()
        };
    }
}
