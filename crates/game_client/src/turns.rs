//! When, within a tick, what the client moves by itself takes its turn: each thing at a moment of its own.
//! All of them in the one frame where a tick ends would hold that frame back, thirty times a second.
//! Everything here goes by the number that names the thing.

use game_sim::TICK_HZ;

/// The parts of a tick its clock counts.
const PARTS: u32 = 1 << 16;
/// The most ticks one frame steps: after a longer one, things are late rather than the frame longer still.
const MOST_TICKS: u32 = 8;

/// What went by of a tick.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct Turns(u32);

/// The time that goes by in one frame.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Passed {
    from: u32,
    due: u64,
}

impl Turns {
    /// `seconds` go by.
    pub fn pass(&mut self, seconds: f32) -> Passed {
        let from = self.0;
        // `as` saturates, and makes 0 of what is no number.
        let due = u64::from(from) + (seconds * TICK_HZ as f32 * PARTS as f32).round() as u64;
        self.0 = (due % u64::from(PARTS)) as u32;
        Passed { from, due }
    }

    /// What went by of the tick of `number`, 0 to 1.
    pub fn part_of(self, number: u32) -> f32 {
        ((self.0 + own_part(number)) % PARTS) as f32 / PARTS as f32
    }
}

impl Passed {
    /// The ticks of `number` that end in it.
    pub fn ticks_of(self, number: u32) -> u32 {
        let ended = |at: u64| (at + u64::from(own_part(number))) / u64::from(PARTS);
        let ticks = ended(self.due) - ended(u64::from(self.from));
        ticks.min(u64::from(MOST_TICKS)) as u32
    }
}

/// Where in a tick the turns of `number` are: spread by the golden ratio.
fn own_part(number: u32) -> u32 {
    number.wrapping_mul(0x9E37_79B9) >> 16
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As many turns as ticks for each, whatever the frames, and what is drawn between two goes on.
    #[test]
    fn each_has_its_turns_at_a_moment_of_its_own() {
        for number in [0, 1, 7, u32::MAX] {
            let mut turns = Turns::default();
            let mut ticks = 0;
            for _ in 0..600 {
                let before = turns.part_of(number);
                let ended = turns.pass(1.0 / 144.0).ticks_of(number);
                ticks += ended;
                let went = turns.part_of(number) + ended as f32 - before;
                assert!((went - 30.0 / 144.0).abs() < 1e-3, "{went}");
            }
            assert!((124..=126).contains(&ticks), "{ticks}");
        }
        let mut turns = Turns::default();
        let passed = turns.pass(1.0 / 60.0);
        let now = (0..1000).filter(|&number| passed.ticks_of(number) == 1);
        assert!((450..=550).contains(&now.count()));
    }

    #[test]
    fn a_long_frame_is_cut_short() {
        let mut turns = Turns::default();
        assert_eq!(turns.pass(60.0).ticks_of(3), MOST_TICKS);
        assert_eq!(turns.pass(f32::NAN).ticks_of(3), 0);
    }
}
