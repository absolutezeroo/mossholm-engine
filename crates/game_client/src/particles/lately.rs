//! Where the effects that keep `apart` started of late ([`Lately`]): what tells that another is one too many.

use std::collections::BTreeMap;

use bevy::prelude::*;
use game_content::particles::Apart;

/// The most starts of one effect that are remembered: the oldest is forgotten first.
const KEPT: usize = 128;

/// By the effect's row in the tally: where each start was, and until when it counts.
#[derive(Default, Debug)]
pub(crate) struct Lately {
    now_s: f64,
    starts: BTreeMap<usize, Vec<(Vec3, f64)>>,
}

impl Lately {
    /// `seconds` go by.
    pub(super) fn pass(&mut self, seconds: f32) {
        self.now_s += f64::from(seconds);
        let now = self.now_s;
        self.starts.retain(|_, starts| {
            starts.retain(|(_, until)| *until > now);
            !starts.is_empty()
        });
    }

    /// Whether the effect of `row` may start at `at`; if so, no other does as near and as soon.
    pub(super) fn takes(&mut self, row: usize, at: Vec3, apart: Apart) -> bool {
        let starts = self.starts.entry(row).or_default();
        if (starts.iter()).any(|(other, _)| other.distance(at) < apart.blocks) {
            return false;
        }
        if starts.len() >= KEPT {
            starts.remove(0);
        }
        starts.push((at, self.now_s + f64::from(apart.seconds)));
        true
    }

    pub(super) fn clear(&mut self) {
        self.starts.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const APART: Apart = Apart {
        blocks: 4.0,
        seconds: 0.5,
    };

    #[test]
    fn another_as_near_and_as_soon_is_one_too_many() {
        let mut lately = Lately::default();
        assert!(lately.takes(0, Vec3::ZERO, APART));
        assert!(!lately.takes(0, Vec3::X * 3.0, APART));
        assert!(lately.takes(1, Vec3::ZERO, APART), "another effect");
        // Far enough from the first; the one between them, that did not start, keeps nothing away.
        assert!(lately.takes(0, Vec3::X * 4.0, APART));
        lately.pass(0.25);
        assert!(!lately.takes(0, Vec3::ZERO, APART));
        lately.pass(0.25);
        assert!(lately.takes(0, Vec3::ZERO, APART));
    }

    #[test]
    fn what_is_remembered_is_bounded_and_forgotten() {
        let mut lately = Lately::default();
        for number in 0..=KEPT {
            assert!(lately.takes(0, Vec3::X * (number * 4) as f32, APART));
        }
        assert_eq!(lately.starts[&0].len(), KEPT);
        assert!(lately.takes(0, Vec3::ZERO, APART), "the oldest went");
        lately.pass(1.0);
        assert!(lately.starts.is_empty());
    }
}
