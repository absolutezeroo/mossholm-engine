//! A link's edit requests waiting for their tick (ADR 0070). The client simulates a few ticks
//! ahead of the server: an edit applied on arrival is judged against where the player was
//! before the click (a block placed under a jump refused, the ground dug underfoot gone too
//! early). So each request names the last tick its client had simulated, and waits here until
//! the server has simulated it too: both apply it between the same two ticks.
//!
//! The tick is the client's word, so it only ever delays: a request later than its tick is
//! applied at once, one naming a tick no client leads by ([`MAX_EDIT_LEAD_TICKS`]) too, and a
//! link holds at most [`MAX_HELD_EDITS`]. Requests keep their order whatever they name: the
//! client reads an ack as the answer to every edit before it.

use std::collections::VecDeque;

use bevy::prelude::*;
use game_protocol::Edit;
use game_sim::{EDIT_COOLDOWN_TICKS, Tick};

/// How far ahead of the server a request's tick may be and still be waited for (one second):
/// a client leads by its margin only once its messages have travelled, a few ticks on a good
/// link, more under jitter.
pub(super) const MAX_EDIT_LEAD_TICKS: u32 = game_sim::TICK_HZ;

/// Requests one link may have waiting: what the cooldown lets a client predict within
/// [`MAX_EDIT_LEAD_TICKS`], twice over.
pub(super) const MAX_HELD_EDITS: usize = 2 * (MAX_EDIT_LEAD_TICKS / EDIT_COOLDOWN_TICKS) as usize;

/// One edit request, as its link sent it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct HeldEdit {
    pub seq: u32,
    /// The last tick the client had simulated.
    pub tick: Tick,
    pub edit: Edit,
}

/// Server, on each connected client's link entity (with its [`EditLimiter`](super::EditLimiter)):
/// its requests waiting, in arrival order.
#[derive(Component, Default, Debug)]
pub(crate) struct HeldEdits(VecDeque<HeldEdit>);

impl HeldEdits {
    /// Whether there was room for `request`.
    #[must_use]
    pub(crate) fn push(&mut self, request: HeldEdit) -> bool {
        let room = self.0.len() < MAX_HELD_EDITS;
        if room {
            self.0.push_back(request);
        }
        room
    }

    /// The next request to apply once the server has simulated `now`, if its turn has come.
    pub(super) fn take_due(&mut self, now: Tick) -> Option<HeldEdit> {
        let next = self.0.front()?;
        // Wrapping: a late request's lead is huge, so out of the range too.
        let lead = next.tick.0.wrapping_sub(now.0);
        if (1..=MAX_EDIT_LEAD_TICKS).contains(&lead) {
            return None;
        }
        self.0.pop_front()
    }
}

#[cfg(test)]
mod tests {
    use game_voxel::BlockPos;

    use super::*;

    fn request(seq: u32, tick: u32) -> HeldEdit {
        HeldEdit {
            seq,
            tick: Tick(tick),
            edit: Edit::Break {
                block: BlockPos::new(0, 0, 0),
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
            .map(|request| request.seq)
            .collect()
    }

    #[test]
    fn a_request_waits_for_its_tick() {
        let mut held = held(&[(0, 100), (1, 106)]);
        assert_eq!(due(&mut held, 99), []);
        assert_eq!(due(&mut held, 100), [0]);
        assert_eq!(due(&mut held, 105), []);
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
            [],
            "the longest wait"
        );
    }

    /// An ack answers every older edit: a request never passes one sent before it.
    #[test]
    fn requests_keep_their_order_whatever_their_ticks() {
        let mut held = held(&[(0, 110), (1, 90), (2, 105)]);
        assert_eq!(due(&mut held, 109), []);
        assert_eq!(due(&mut held, 110), [0, 1, 2]);
    }

    #[test]
    fn the_wait_is_right_across_the_tick_wrap() {
        let mut held = held(&[(0, 1)]);
        assert_eq!(due(&mut held, u32::MAX), []);
        assert_eq!(due(&mut held, 0), []);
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
