//! Which worlds the list shows, and in which order. What is compared is made ready once, when the worlds or the
//! language change; a letter typed only goes through it, and another order only sorts.
//!
//! Worlds are known here by their place in [`WorldList`](super::WorldList), read again with it.

use std::cmp::Ordering;
use std::fmt::{self, Write as _};
use std::hash::{DefaultHasher, Hasher as _};
use std::sync::Arc;

use super::{WorldEntry, WorldStatus};
use crate::search::{Words, folded, natural};
use crate::texts::{Texts, WorldOrder};
use crate::ui::long::RowKey;
use crate::ui::scroll::Anchor;

/// What can be done of a world, the most in need of the player first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) enum Standing {
    /// It cannot be played.
    Blocked,
    /// Play asks something first.
    Asks,
    Ready,
}

impl Standing {
    /// The match names every status, so that a new one does not compile until it is judged here.
    pub(super) fn of(status: &WorldStatus) -> Self {
        match status {
            WorldStatus::Ready | WorldStatus::RemovalInterrupted => Self::Ready,
            WorldStatus::MissingContent(_)
            | WorldStatus::DamagedSpawn(_)
            | WorldStatus::NewLand(_) => Self::Asks,
            WorldStatus::Unreadable(_) | WorldStatus::PartlyDeleted | WorldStatus::Locked => {
                Self::Blocked
            }
        }
    }
}

/// What a world is compared by.
#[derive(Debug)]
struct Indexed {
    /// Its name alone.
    name: String,
    /// All that is searched, a line each: no word goes over two.
    text: String,
    key: RowKey,
}

/// What a world says, as a number: another one may make its row of another height.
fn stamp(world: &WorldEntry) -> u64 {
    struct Hashed(DefaultHasher);
    impl fmt::Write for Hashed {
        fn write_str(&mut self, words: &str) -> fmt::Result {
            self.0.write(words.as_bytes());
            Ok(())
        }
    }
    let mut hashed = Hashed(DefaultHasher::new());
    // Into a number, which takes everything.
    let _ = write!(hashed, "{world:?}");
    hashed.0.finish()
}

/// An order, and whether it is turned round.
pub(super) type Order = (WorldOrder, bool);

/// What the list shows, as it was last built.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub(super) struct Built {
    pub worlds: Vec<usize>,
    pub searching: bool,
}

#[derive(bevy::prelude::Resource, Default, Debug)]
pub(super) struct WorldView {
    indexed: Vec<Indexed>,
    /// Every world, in the order chosen.
    sorted: Vec<usize>,
    order: Order,
    words: Words,
    pub(super) built: Built,
    /// Its worlds, as their list knows its rows.
    pub(super) keys: Arc<[RowKey]>,
    /// Where the list was before the search.
    pub(super) before: Option<Anchor>,
}

impl WorldView {
    /// Makes ready what is compared of `worlds`, whose words are in `texts`; then sorts them.
    pub(super) fn read(&mut self, worlds: &[WorldEntry], texts: &Texts, order: Order) {
        self.indexed = (worlds.iter())
            .map(|world| {
                let name = folded(&world.name);
                let mode = world.mode.as_ref().map(|mode| texts.name("mode", mode));
                let mut text = name.clone();
                for more in mode.iter().chain(&world.packs) {
                    text.push('\n');
                    text.push_str(&folded(more));
                }
                let key = RowKey {
                    id: Arc::from(world.id.as_str()),
                    stamp: stamp(world),
                };
                Indexed { name, text, key }
            })
            .collect();
        self.sort(worlds, order);
    }

    /// Whether that is another order than before.
    pub(super) fn is_sorted_by(&self, order: Order) -> bool {
        self.order == order
    }

    pub(super) fn sort(&mut self, worlds: &[WorldEntry], order: Order) {
        self.order = order;
        self.sorted = (0..self.indexed.len().min(worlds.len())).collect();
        let indexed = &self.indexed;
        self.sorted.sort_by(|&a, &b| {
            let ((Some(world_a), Some(world_b)), (Some(own_a), Some(own_b))) = (
                (worlds.get(a), worlds.get(b)),
                (indexed.get(a), indexed.get(b)),
            ) else {
                return a.cmp(&b);
            };
            compare((world_a, &own_a.name), (world_b, &own_b.name), order).then(a.cmp(&b))
        });
    }

    /// Looks for `typed`; whether these are other words than before.
    pub(super) fn look_for(&mut self, typed: &str) -> bool {
        let words = Words::of(typed);
        let others = words != self.words;
        self.words = words;
        others
    }

    /// The list shows `found`, from here on.
    pub(super) fn show(&mut self, found: Built) {
        let worlds = found.worlds.iter();
        self.keys = worlds
            .filter_map(|world| self.indexed.get(*world))
            .map(|world| world.key.clone())
            .collect();
        self.built = found;
    }

    /// What the list is to show.
    pub(super) fn found(&self) -> Built {
        let has = |world: &usize| {
            (self.indexed.get(*world)).is_some_and(|world| self.words.are_in(&world.text))
        };
        Built {
            worlds: self.sorted.iter().copied().filter(has).collect(),
            searching: !self.words.is_empty(),
        }
    }
}

/// `a` and `b`, each a world and its name as it is compared. Turned round, only what the order is about is: worlds
/// without a date stay last, and those it says nothing of keep their own order.
fn compare(
    (a, name_a): (&WorldEntry, &str),
    (b, name_b): (&WorldEntry, &str),
    (order, reversed): Order,
) -> Ordering {
    let turned = |order: Ordering| if reversed { order.reverse() } else { order };
    let played = |turned: &dyn Fn(Ordering) -> Ordering| match (a.last_played, b.last_played) {
        (Some(a), Some(b)) => turned(b.cmp(&a)),
        (a, b) => b.is_some().cmp(&a.is_some()),
    };
    match order {
        WorldOrder::Played => played(&turned),
        WorldOrder::Name => turned(natural(name_a, name_b)),
        WorldOrder::Trouble => turned(Standing::of(&a.status).cmp(&Standing::of(&b.status)))
            .then_with(|| played(&|order| order)),
    }
}

#[cfg(test)]
mod tests;
