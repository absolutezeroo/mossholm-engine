//! When the text of a debug panel is written again ([`Refresh`]): a few times a second. A text that
//! changes is laid out again, which costs a part of each frame the panel is there to measure.

use std::time::Duration;

/// Between two writings: often enough to follow a position, too slow to weigh on the frames.
const EVERY: Duration = Duration::from_millis(100);

/// The moment from which a panel's text is due again; at once for a panel never written.
#[derive(Default, Debug)]
pub(super) struct Refresh {
    next: Duration,
}

impl Refresh {
    /// Whether the text is to be written at `now`, which counts as done when it is. `at_once`: what
    /// it shows has just been asked for.
    pub(super) fn is_due(&mut self, now: Duration, at_once: bool) -> bool {
        if !at_once && now < self.next {
            return false;
        }
        self.next = now + EVERY;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_written_at_once_then_now_and_then() {
        let mut refresh = Refresh::default();
        let ms = Duration::from_millis;
        assert!(refresh.is_due(ms(0), false), "never written");
        assert!(!refresh.is_due(ms(4), false));
        assert!(!refresh.is_due(ms(99), false));
        assert!(refresh.is_due(ms(100), false));
        // Asked for: written at once, and the wait starts again.
        assert!(refresh.is_due(ms(150), true));
        assert!(!refresh.is_due(ms(249), false));
        assert!(refresh.is_due(ms(250), false));
    }
}
