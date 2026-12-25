//! The watch over a card and a server made of numbers: chunks come and go a few columns a second,
//! and blocks of memory are given back at once, or never.

use super::*;

const LIMIT: u64 = 2_048 * MIB;
const BLOCK: u64 = 128 * MIB;

struct Card {
    watch: Watch,
    asked: u8,
    columns: usize,
    /// What a column of chunks takes, in KiB.
    column_kib: u64,
    /// What the rest of the game takes.
    base: u64,
    /// Whether an emptied block is given back.
    gives_back: bool,
    taken: u64,
    lowered: Vec<u8>,
}

impl Card {
    fn new(asked: u8) -> Self {
        Self {
            watch: Watch {
                limit: LIMIT,
                ..Watch::default()
            },
            asked,
            columns: 0,
            column_kib: 768,
            base: 300 * MIB,
            gives_back: true,
            taken: 0,
            lowered: Vec::new(),
        }
    }

    fn run(&mut self, measures: usize) {
        for _ in 0..measures {
            let kept = columns_held(self.asked);
            self.columns = if self.columns > kept {
                kept.max(self.columns - self.columns.min(200))
            } else {
                kept.min(self.columns + 50)
            };
            let used = self.base + self.columns as u64 * self.column_kib * 1024;
            let blocks = used.next_multiple_of(BLOCK);
            self.taken = if self.gives_back {
                blocks
            } else {
                blocks.max(self.taken)
            };
            let lowered = self.watch.judge(Measure {
                taken: self.taken,
                columns: self.columns,
                asked: self.asked,
                view: self.asked,
                block: BLOCK,
            });
            if let Some(lowered) = lowered {
                assert!(lowered < self.asked, "{lowered} from {}", self.asked);
                self.asked = lowered;
                self.lowered.push(lowered);
            }
        }
    }
}

#[test]
fn a_view_that_fits_is_left_alone() {
    let mut card = Card::new(16);
    card.run(1_000);
    assert_eq!((card.asked, card.lowered.len()), (16, 0));
}

/// Audit CLIENT-01: the memory stays near the limit, at the price of one smaller view, where it
/// went on to the end of the card.
#[test]
fn a_view_too_large_is_lowered_once_and_stays() {
    for gives_back in [true, false] {
        let mut card = Card::new(32);
        card.gives_back = gives_back;
        card.run(1_000);
        assert_eq!(card.lowered.len(), 1, "{:?}", card.lowered);
        assert!((16..32).contains(&card.asked), "{}", card.asked);
        assert!(card.taken <= LIMIT + BLOCK, "{} MiB", card.taken / MIB);
    }
}

/// Land that takes more lowers it again; back over light land, it stays: a view that came back
/// up would load and unload the same chunks for ever.
#[test]
fn heavier_land_lowers_it_again_and_lighter_land_does_not_raise_it() {
    let mut card = Card::new(32);
    card.run(500);
    let first = card.asked;
    card.column_kib *= 2;
    card.run(500);
    assert!(card.asked < first);
    assert!(card.taken <= LIMIT, "{} MiB", card.taken / MIB);
    let (second, count) = (card.asked, card.lowered.len());
    card.column_kib /= 4;
    card.run(500);
    assert_eq!((card.asked, card.lowered.len()), (second, count));
}

/// The rest of the game alone is past the limit: the view goes down and stays there, with no more
/// steps than there are distances.
#[test]
fn a_limit_out_of_reach_ends_at_a_small_view() {
    let mut card = Card::new(32);
    card.base = 3_000 * MIB;
    card.run(2_000);
    let count = card.lowered.len();
    assert!(count > 0 && card.asked < 32);
    card.run(2_000);
    assert_eq!(card.lowered.len(), count);
}

/// The player asks for more after it was lowered: tried again, and lowered again once it takes a
/// block more than what was seen.
#[test]
fn a_view_asked_for_again_is_judged_again() {
    let mut card = Card::new(32);
    card.gives_back = false;
    card.run(500);
    assert_eq!(card.lowered.len(), 1);
    card.asked = 32;
    card.run(500);
    assert_eq!(card.lowered.len(), 2);
    assert!(card.taken <= LIMIT + 3 * BLOCK, "{} MiB", card.taken / MIB);
}
