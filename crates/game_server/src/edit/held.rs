//! A link's edit requests waiting for their tick (ADR 0070). The client simulates a few ticks
//! ahead of the server: an edit applied on arrival is judged against where the player was
//! before the click (a block placed under a jump refused, the ground dug underfoot gone too
//! early). So each request names the last tick its client had simulated, and waits here until
//! the server has simulated it too: both apply it between the same two ticks.
//!
//! The tick is the client's word, so it only ever delays: a request later than its tick is
//! applied at once, one naming a tick no client leads by ([`MAX_EDIT_LEAD_TICKS`]) too, and a
//! link holds at most [`MAX_HELD_EDITS`]. Requests keep their order whatever they name: the
//! client reads an ack as the answer to every edit before it. A client's clock goes back when it
//! ran too far ahead (lightyear's `LocalTimelineShift`): the ticks its requests named before are
//! no longer the ones it plays, so they wait no more.

use std::collections::VecDeque;

use bevy::prelude::*;
use game_protocol::Edit;
use game_sim::{EDIT_COOLDOWN_TICKS, Tick};
use game_voxel::{BlockPos, ItemTypeId};

/// How far ahead of the server a request's tick may be and still be waited for (one second):
/// a client leads by its margin only once its messages have travelled, a few ticks on a good
/// link, more under jitter.
pub(super) const MAX_EDIT_LEAD_TICKS: u32 = game_sim::TICK_HZ;

/// Requests one link may have waiting: what the cooldown lets a client predict within
/// [`MAX_EDIT_LEAD_TICKS`], each edit with a mining started and one let go before it.
pub(super) const MAX_HELD_EDITS: usize = 3 * (MAX_EDIT_LEAD_TICKS / EDIT_COOLDOWN_TICKS) as usize;

/// One request, as its link sent it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct HeldEdit {
    /// The last tick the client had simulated.
    pub tick: Tick,
    pub request: HeldRequest,
}

/// What a link asks, in the order it asked it: a break is judged against the mining started
/// before it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum HeldRequest {
    /// `ClientIntent::EditRequest`: answered by an ack of `seq`.
    Edit { seq: u32, edit: Edit },
    /// `ClientIntent::Mine` (ADR 0023): not answered.
    Mine {
        block: BlockPos,
        item: Option<ItemTypeId>,
    },
    /// `ClientIntent::StopMining` (ADR 0074): not answered.
    StopMining,
}

impl HeldRequest {
    /// Whether it only says what is mined from now on.
    fn is_mining(&self) -> bool {
        matches!(self, Self::Mine { .. } | Self::StopMining)
    }
}

/// Server, on each connected client's link entity (with its [`EditLimiter`](super::EditLimiter)):
/// its requests waiting, in arrival order.
#[derive(Component, Default, Debug)]
pub(crate) struct HeldEdits(VecDeque<HeldEdit>);

impl HeldEdits {
    /// Whether there was room for `request`. A mining started right after another takes its
    /// place, and that of its stop: only the last one times anything, and a sweep over many blocks
    /// must not fill the queue the edits wait in. So at most a start and its stop wait between two
    /// edits.
    #[must_use]
    pub(crate) fn push(&mut self, request: HeldEdit) -> bool {
        let replaces = |last: &HeldEdit| match request.request {
            HeldRequest::Edit { .. } => false,
            HeldRequest::Mine { .. } => last.request.is_mining(),
            HeldRequest::StopMining => last.request == HeldRequest::StopMining,
        };
        while self.0.back().is_some_and(replaces) {
            self.0.pop_back();
        }
        let room = self.0.len() < MAX_HELD_EDITS;
        if room {
            self.0.push_back(request);
        }
        room
    }

    /// Whether an edit waits, due or not.
    pub(crate) fn has_edit(&self) -> bool {
        let edits = |held: &HeldEdit| matches!(held.request, HeldRequest::Edit { .. });
        self.0.iter().any(edits)
    }

    /// The next request to apply once the server has simulated `now`, if its turn has come.
    pub(super) fn take_due(&mut self, now: Tick) -> Option<HeldEdit> {
        let next = self.0.front()?;
        let went_back = || {
            self.0
                .iter()
                .skip(1)
                .any(|later| is_before(later.tick, next.tick))
        };
        if is_ahead(next.tick, now) && !went_back() {
            return None;
        }
        self.0.pop_front()
    }
}

/// Whether what a client says it did at `tick` waits, the server having simulated `now`: it is ahead,
/// and by no more than a client leads.
pub(crate) fn is_ahead(tick: Tick, now: Tick) -> bool {
    // Wrapping: a late request's lead is huge, so out of the range too.
    (1..=MAX_EDIT_LEAD_TICKS).contains(&tick.0.wrapping_sub(now.0))
}

/// Whether `tick` comes before `other`, the counter wrapping.
fn is_before(tick: Tick, other: Tick) -> bool {
    tick.0.wrapping_sub(other.0) > u32::MAX / 2
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: [u32; 0] = [];

    fn request(seq: u32, tick: u32) -> HeldEdit {
        HeldEdit {
            tick: Tick(tick),
            request: HeldRequest::Edit {
                seq,
                edit: Edit::Break {
                    block: BlockPos::new(0, 0, 0),
                },
            },
        }
    }

    fn held(requests: &[(u32, u32)]) -> HeldEdits {
        let mut held = HeldEdits::default();
        for &(seq, tick) in requests {
            assert!(held.push(request(seq, tick)));
        }
        held
    }

    /// The numbers of the requests due at `now`.
    fn due(held: &mut HeldEdits, now: u32) -> Vec<u32> {
        std::iter::from_fn(|| held.take_due(Tick(now)))
            .filter_map(|held| match held.request {
                HeldRequest::Edit { seq, .. } => Some(seq),
                HeldRequest::Mine { .. } | HeldRequest::StopMining => None,
            })
            .collect()
    }

    #[test]
    fn a_request_waits_for_its_tick() {
        let mut held = held(&[(0, 100), (1, 106)]);
        assert_eq!(due(&mut held, 99), NONE);
        assert_eq!(due(&mut held, 100), [0]);
        assert_eq!(due(&mut held, 105), NONE);
        // The server skipped a frame: applied as soon as it can be.
        assert_eq!(due(&mut held, 108), [1]);
    }

    #[test]
    fn a_late_request_and_an_absurd_tick_are_applied_at_once() {
        for tick in [99, 1, 0, 100 + MAX_EDIT_LEAD_TICKS + 1, u32::MAX, 1 << 31] {
            assert_eq!(due(&mut held(&[(7, tick)]), 100), [7], "tick {tick}");
        }
        assert_eq!(
            due(&mut held(&[(7, 100 + MAX_EDIT_LEAD_TICKS)]), 100),
            NONE,
            "the longest wait"
        );
    }

    /// A sweep over blocks sends a mining for each: only the last one before an edit waits.
    #[test]
    fn a_mining_takes_the_place_of_the_one_queued_just_before_it() {
        let mine = |x: i32, tick: u32| HeldEdit {
            tick: Tick(tick),
            request: HeldRequest::Mine {
                block: BlockPos::new(x, 0, 0),
                item: None,
            },
        };
        let mut held = HeldEdits::default();
        let sent = [
            mine(0, 100),
            mine(1, 101),
            request(0, 102),
            mine(2, 103),
            mine(3, 104),
        ];
        for one in sent {
            assert!(held.push(one));
        }
        let applied: Vec<_> = std::iter::from_fn(|| held.take_due(Tick(200))).collect();
        assert_eq!(applied, [sent[1], sent[2], sent[4]]);
    }

    /// A stop never takes the place of the start before it (one still waiting for its tick when the
    /// button is let go is seen all the same), and a client that
    /// starts and stops without end fills nothing.
    #[test]
    fn a_start_and_its_stop_are_all_that_waits_between_two_edits() {
        let mine = HeldRequest::Mine {
            block: BlockPos::new(0, 0, 0),
            item: None,
        };
        let mut held = HeldEdits::default();
        for tick in 0..1000 {
            for request in [mine, HeldRequest::StopMining, HeldRequest::StopMining] {
                let tick = Tick(tick);
                assert!(held.push(HeldEdit { tick, request }));
            }
        }
        assert!(held.push(request(0, 1000)));
        let applied: Vec<_> = std::iter::from_fn(|| held.take_due(Tick(1000)))
            .map(|held| held.request)
            .collect();
        assert_eq!(
            applied,
            [mine, HeldRequest::StopMining, request(0, 1000).request]
        );
    }

    /// An ack answers every older edit: a request never passes one sent before it.
    #[test]
    fn requests_keep_their_order_whatever_their_ticks() {
        let mut held = held(&[(0, 105), (1, 90), (2, 105), (3, 110)]);
        assert_eq!(due(&mut held, 105), [0, 1, 2]);
        assert_eq!(due(&mut held, 110), [3]);
    }

    /// The client's clock jumped back: what it asked before no longer waits for ticks it will
    /// play again, and does not hold back what it asks now. Failed before: three honest clicks
    /// waited behind the first, then were refused by its cooldown.
    #[test]
    fn requests_from_before_a_clock_jump_wait_no_more() {
        let mut held = held(&[(0, 120), (1, 126)]);
        assert_eq!(due(&mut held, 100), NONE);
        assert!(held.push(request(2, 107)));
        assert_eq!(due(&mut held, 101), [0, 1]);
        assert_eq!(due(&mut held, 106), NONE);
        assert_eq!(due(&mut held, 107), [2]);
        // Across the wrap, a later tick is a smaller number: no jump.
        let mut held = super::tests::held(&[(0, u32::MAX), (1, 5)]);
        assert_eq!(due(&mut held, u32::MAX - 1), NONE);
    }

    #[test]
    fn the_wait_is_right_across_the_tick_wrap() {
        let mut held = held(&[(0, 1)]);
        assert_eq!(due(&mut held, u32::MAX), NONE);
        assert_eq!(due(&mut held, 0), NONE);
        assert_eq!(due(&mut held, 1), [0]);
    }

    #[test]
    fn a_full_queue_takes_nothing_more_until_one_leaves() {
        let mut held = HeldEdits::default();
        let mut room = 0;
        while held.push(request(room, 110)) {
            room += 1;
        }
        assert_eq!(usize::try_from(room).unwrap(), MAX_HELD_EDITS);
        assert_eq!(due(&mut held, 110).len(), MAX_HELD_EDITS);
        assert!(held.push(request(room, 110)));
    }
}
