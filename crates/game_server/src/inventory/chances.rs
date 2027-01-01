//! What recipes give by chance (ADR 0092): drawn from a seed no client knows, a new one at each start.

use std::hash::{BuildHasher, RandomState};

use game_content::recipes::ALWAYS;
use game_worldgen::splitmix64;

/// Where the draws come from, one [`Drawn`] for each thing done.
#[derive(Default)]
pub(super) struct Chances {
    seed: RandomState,
    given: u64,
}

impl Chances {
    pub(super) fn next(&mut self) -> Drawn {
        self.given = self.given.wrapping_add(1);
        Drawn(Some(self.seed.hash_one(self.given)))
    }
}

/// The draws of one thing done: the same as often as they are asked for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Drawn(Option<u64>);

impl Drawn {
    /// Everything is given, whatever its chance: what room is judged with.
    pub(super) const ALL: Self = Self(None);

    /// A number under `most`, which is above 0.
    pub(super) fn under(self, most: u32) -> u32 {
        let drawn = self.0.unwrap_or(0) % u64::from(most.max(1));
        u32::try_from(drawn).unwrap_or(0)
    }

    /// Of `times`, how often what is given with this `chance`, the recipe's thing numbered `which`, is.
    pub(super) fn times(self, which: usize, chance: u16, times: u16) -> u16 {
        let Some(seed) = self.0.filter(|_| chance < ALWAYS) else {
            return times;
        };
        let which = splitmix64(seed ^ which as u64);
        let given = |time: &u16| splitmix64(which ^ u64::from(*time)) % u64::from(ALWAYS);
        let drawn = (0..times).filter(|time| given(time) < u64::from(chance));
        u16::try_from(drawn.count()).unwrap_or(times)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thing_is_given_about_as_often_as_it_says() {
        let mut chances = Chances::default();
        let drawn = chances.next();
        assert_eq!(drawn.times(1, ALWAYS, 64), 64);
        assert_eq!(drawn.times(1, 0, 64), 0);
        assert_eq!(Drawn::ALL.times(1, 1, 64), 64);
        let many = drawn.times(1, 250, 40_000);
        assert!((9_000..11_000).contains(&many), "{many}");
        assert_eq!(
            drawn.times(1, 250, 40_000),
            many,
            "the same when asked again"
        );
        let next = chances.next();
        assert_ne!(next, drawn);
    }

    #[test]
    fn two_things_of_one_making_are_drawn_apart() {
        let drawn = Chances::default().next();
        let of = |which| -> Vec<u16> {
            (1..200)
                .map(|times| drawn.times(which, 500, times))
                .collect()
        };
        assert_ne!(of(1), of(2));
    }
}
