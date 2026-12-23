//! `crowd` walks short legs in random directions: on average it stays near where it spawned,
//! so crowd bots gather around the spawn point, the worst case for replication (every player
//! sees every other).

use game_protocol::MoveInput;

use super::{Act, BotRng, Decide, Seen, Start};

/// The current leg's input and the ticks left in it.
#[derive(Clone, Debug, Default)]
pub struct Crowd {
    leg: MoveInput,
    left: u64,
}

impl Decide for Crowd {
    type Params = ();

    fn new(_: &Start, (): &()) -> Self {
        Self::default()
    }

    fn decide(&mut self, _: &Seen<'_>, rng: &mut BotRng, act: &mut Act<'_>) {
        if self.left == 0 {
            self.left = 15 + rng.below(76);
            // Two legs in three walk, the third stands.
            let walks = rng.below(3) < 2;
            self.leg = MoveInput {
                yaw: rng.yaw(),
                buttons: if walks { MoveInput::FORWARD } else { 0 },
                ..MoveInput::default()
            };
        }
        self.left -= 1;
        act.input = self.leg;
    }
}
