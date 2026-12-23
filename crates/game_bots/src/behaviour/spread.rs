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
        act.input = straight_ahead(self.heading, seen.tick);
    }
}

/// Sprinting along `heading`.
pub(super) fn straight_ahead(heading: u16, tick: u64) -> MoveInput {
    // A jump every second gets it over a one-block step.
    let jump = if tick.is_multiple_of(30) {
        MoveInput::JUMP
    } else {
        0
    };
    MoveInput {
        yaw: heading,
        buttons: MoveInput::FORWARD | MoveInput::SPRINT | jump,
        ..MoveInput::default()
    }
}
