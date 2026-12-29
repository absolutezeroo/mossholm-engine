//! Where a body was in the last ticks: what a blow puts it back by, since its attacker saw it late (ADR 0101).
//! Only what moves writes: a body that stands still has nothing here that counts, and costs nothing.
//!
//! The creatures write their own as they move; the players' ([`PlayerTrail`]) is written once a tick is simulated
//! (`striking::players`).

use std::collections::VecDeque;

use bevy::prelude::*;
use game_sim::{BodyState, Posture, TICK_HZ};
use game_voxel::SubBlockPos;

/// The farthest back a body may be put, in ticks: half a second.
pub(crate) const MOST_BACK: u64 = TICK_HZ as u64 / 2;

/// The places one body left, the oldest first.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct Trail(VecDeque<Left>);

/// A body was here at `tick`, and is elsewhere at the next.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Left {
    tick: u64,
    feet: SubBlockPos,
    posture: Posture,
}

impl Trail {
    /// At `tick` it was at `feet`, held in `posture`; it is not at the next. The ticks come in their order.
    pub fn leaves(&mut self, tick: u64, feet: SubBlockPos, posture: Posture) {
        while (self.0.front()).is_some_and(|left| left.tick + MOST_BACK < tick) {
            self.0.pop_front();
        }
        self.0.push_back(Left {
            tick,
            feet,
            posture,
        });
    }

    /// Where it was at `tick`, no farther back than [`MOST_BACK`]; `None`: where it still is.
    pub fn at(&self, tick: u64) -> Option<(SubBlockPos, Posture)> {
        // The first it left at that tick or later: it was there all the while before.
        let left = self.0.iter().find(|left| left.tick >= tick)?;
        Some((left.feet, left.posture))
    }
}

/// On a player: where it was in the last ticks, by the world's clock.
#[derive(Component, Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct PlayerTrail {
    trail: Trail,
    /// Where it was as the last tick ended, and how; `None` until one did.
    last: Option<(SubBlockPos, BodyState)>,
}

impl PlayerTrail {
    /// As the tick `now` ends it is at `feet`, held as `body` says. Another body than before was never there.
    pub fn follow(&mut self, now: u64, feet: SubBlockPos, body: BodyState) {
        let there = (feet, body);
        match self.last.replace(there) {
            Some((_, last)) if last.body != body.body => self.trail = Trail::default(),
            Some(last) if last != there => {
                self.trail
                    .leaves(now.saturating_sub(1), last.0, last.1.posture);
            }
            _ => {}
        }
    }

    /// It is put elsewhere, or comes back to life: nobody saw it on the way.
    pub fn forget(&mut self) {
        *self = Self::default();
    }

    /// As [`Trail::at`].
    pub fn at(&self, tick: u64) -> Option<(SubBlockPos, Posture)> {
        self.trail.at(tick)
    }
}

#[cfg(test)]
mod tests {
    use game_sim::BodyId;

    use super::*;

    fn place(x: i32) -> SubBlockPos {
        SubBlockPos::new(x, 0, 0)
    }

    #[test]
    fn a_body_is_put_back_where_it_was_at_each_tick() {
        let mut trail = Trail::default();
        assert_eq!(trail.at(0), None);
        // At 1 at the ticks up to 10, at 2 up to 14, at 3 since.
        trail.leaves(10, place(1), Posture::Standing);
        trail.leaves(14, place(2), Posture::Sneaking);
        let at = |tick| trail.at(tick).map(|(feet, _)| feet.x);
        assert_eq!([at(3), at(10), at(11), at(14)], [1, 1, 2, 2].map(Some));
        assert_eq!(at(15), None);
        assert_eq!(trail.at(12), Some((place(2), Posture::Sneaking)));
    }

    #[test]
    fn what_is_too_old_to_count_is_not_kept() {
        let mut trail = Trail::default();
        for tick in 0..1000_u32 {
            trail.leaves(tick.into(), place(tick.cast_signed()), Posture::Standing);
        }
        assert_eq!(trail.0.len() as u64, MOST_BACK + 1);
        // One tick after the last it left: as far back as a blow may look.
        let now = 1000;
        let far = trail.at(now - MOST_BACK).unwrap();
        assert_eq!(far.0, place(1000 - i32::try_from(MOST_BACK).unwrap()));
    }

    /// It goes one step a tick from tick 1, at `x` as tick `x` ends, but for ticks 4 and 5 where it stands.
    #[test]
    fn a_player_is_followed_as_it_moves_and_not_as_it_stands() {
        let mut trail = PlayerTrail::default();
        let body = BodyState::default();
        for (tick, x) in [(1, 1), (2, 2), (3, 3), (4, 3), (5, 3), (6, 6)] {
            trail.follow(tick, place(x), body);
        }
        let at = |tick| trail.at(tick).map(|(feet, _)| feet.x);
        assert_eq!([1, 2, 3, 4, 5].map(at), [1, 2, 3, 3, 3].map(Some));
        assert_eq!(at(6), None, "where it is");
        assert_eq!(trail.trail.0.len(), 3, "nothing written as it stands");
        // It stoops where it is: the box it had counts.
        let stooped = BodyState {
            posture: Posture::Sneaking,
            ..body
        };
        trail.follow(7, place(6), stooped);
        assert_eq!(trail.at(6), Some((place(6), Posture::Standing)));
        let other = BodyState {
            body: BodyId(3),
            ..body
        };
        trail.follow(8, place(6), other);
        assert_eq!(trail.at(6), None, "another body was never there");
    }
}
