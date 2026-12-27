//! The way a body finds round what stands before it: a search (A*) over the places it can stand on, made of the
//! same steps as it walks by ([`Around::reaches`]). A pure function of the world it is given.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

use game_voxel::{BlockPos, ChunkPos, SUB_BLOCK_UNITS, SubBlockPos};

use super::way::{Around, Liking, Reached, Wet};

/// How far from where it is a search goes, in blocks, on each axis of the ground.
const FARTHEST: i32 = 48;
/// How far past the straight way there it looks, in blocks: aside, and up and down.
const ASIDE: i32 = 24;
const ABOVE: i32 = 16;
/// How much nearer a way must come that does not go all the way, in blocks.
const NEARER: i64 = 2;
/// How far from who it flees a place is no worse than another, in units.
const TOO_NEAR: i64 = 4 * SUB_BLOCK_UNITS as i64;
/// How many places on a straight line is looked for at most, to leave out those between.
const LONGEST_LINE: usize = 8;

/// What a block of way costs, by what is made of its ground.
const LIKED: i64 = 2;
const ORDINARY: i64 = 4;
const AVOIDED: i64 = 32;
/// What it costs more: to jump, to swim there, to be near who it flees.
const JUMP: i64 = 4;
const SWIM: i64 = 8;
const NEAR: i64 = 12;

/// The way to each cell around one: the four beside it, then the four across.
const BESIDE: [(i32, i32); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];

/// Where a creature wants to be.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Goal {
    /// `near` units from `at`, or nearer.
    Near { at: SubBlockPos, near: i32 },
    /// `far` units from `from`, or farther.
    Away { from: SubBlockPos, far: i32 },
}

/// What a search came to: the places to go through one after the other, each straight on from the one before.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Found {
    Whole(Vec<SubBlockPos>),
    /// It is farther than may be looked for: these come nearer.
    Part(Vec<SubBlockPos>),
    /// There is no way.
    Nowhere,
}

/// How far apart two places are, in units.
fn apart(one: SubBlockPos, other: SubBlockPos) -> i64 {
    let along = |a: i32, b: i32| i64::from(a) - i64::from(b);
    let (x, y, z) = (
        along(one.x, other.x),
        along(one.y, other.y),
        along(one.z, other.z),
    );
    let square = |way: i64| way.saturating_mul(way);
    (square(x).saturating_add(square(y)))
        .saturating_add(square(z))
        .isqrt()
}

/// How far apart two places are on the ground, in units.
pub(super) fn aside(one: SubBlockPos, other: SubBlockPos) -> i64 {
    apart(SubBlockPos { y: 0, ..one }, SubBlockPos { y: 0, ..other })
}

impl Goal {
    /// Whether one whose feet are at `feet` is there.
    pub fn is_met(&self, feet: SubBlockPos) -> bool {
        const UNIT: i64 = SUB_BLOCK_UNITS as i64;
        match *self {
            Self::Near { at, near } => {
                let up = (i64::from(at.y) - i64::from(feet.y)).abs();
                apart(at, feet) <= i64::from(near) || (up <= UNIT && aside(at, feet) <= UNIT / 2)
            }
            Self::Away { from, far } => apart(from, feet) >= i64::from(far),
        }
    }

    /// How far it is from `feet` at least, in units.
    fn left(&self, feet: SubBlockPos) -> i64 {
        match *self {
            Self::Near { at, near } => (aside(at, feet) - i64::from(near)).max(0),
            Self::Away { from, far } => (i64::from(far) - apart(from, feet)).max(0),
        }
    }

    /// Whether `other` is about the same for one at `feet`: what it goes to moved less than a quarter of the way.
    pub fn is_still(&self, other: &Self, feet: SubBlockPos) -> bool {
        let two = i64::from(2 * SUB_BLOCK_UNITS);
        match (*self, *other) {
            (Self::Near { at, .. }, Self::Near { at: to, .. }) => {
                apart(at, to) <= two.max(apart(to, feet) / 4)
            }
            (Self::Away { from, .. }, Self::Away { from: to, .. }) => apart(from, to) <= 2 * two,
            _ => false,
        }
    }
}

/// The corners of the chunks a search from `from` may read, both included.
pub(super) fn region(from: SubBlockPos, goal: &Goal) -> (ChunkPos, ChunkPos) {
    let at = from.block();
    let to = match goal {
        Goal::Near { at, .. } => at.block(),
        Goal::Away { .. } => at,
    };
    let least = |one: i32, other: i32, by: i32| one.min(other).saturating_sub(by);
    let most = |one: i32, other: i32, by: i32| one.max(other).saturating_add(by);
    let low = BlockPos::new(
        least(at.x, to.x, ASIDE).max(at.x.saturating_sub(FARTHEST)),
        least(at.y, to.y, ABOVE).max(at.y.saturating_sub(FARTHEST)),
        least(at.z, to.z, ASIDE).max(at.z.saturating_sub(FARTHEST)),
    );
    let high = BlockPos::new(
        most(at.x, to.x, ASIDE).min(at.x.saturating_add(FARTHEST)),
        most(at.y, to.y, ABOVE).min(at.y.saturating_add(FARTHEST)),
        most(at.z, to.z, ASIDE).min(at.z.saturating_add(FARTHEST)),
    );
    (low.chunk(), high.chunk())
}

/// A place found, and how it is come to.
struct Place {
    at: Reached,
    /// What the way to it costs, in units times the cost of a block.
    cost: i64,
    from: usize,
    left: i64,
    /// Every place beside it was looked at.
    done: bool,
}

/// Looks for a way from `from` to `goal`, `most` places looked at.
pub(super) fn search(around: &Around<'_>, from: SubBlockPos, goal: Goal, most: usize) -> Found {
    let Some(wet) = around.wet(from) else {
        return Found::Nowhere;
    };
    let mut search = Search {
        around,
        goal,
        most,
        region: region(from, &goal),
        // What a block costs at least: no way is ever thought longer than it is.
        least: if around.ground.likes.is_empty() {
            ORDINARY
        } else {
            LIKED
        },
        places: Vec::new(),
        known: BTreeMap::new(),
        next: BinaryHeap::new(),
        cut: false,
    };
    let feet = from;
    let jumps = false;
    search.add(Reached { feet, wet, jumps }, 0, 0);
    // The one that comes the nearest.
    let mut best = 0;
    while let Some(Reverse((_, left, index))) = search.next.pop() {
        let Some(place) = search.places.get_mut(index) else {
            break;
        };
        if std::mem::replace(&mut place.done, true) {
            continue;
        }
        let at = place.at;
        if goal.is_met(at.feet) {
            return Found::Whole(search.way(index));
        }
        if (search.places.get(best)).is_none_or(|best| left < best.left) {
            best = index;
        }
        search.look_from(index, at, from);
    }
    let nearer = goal.left(from) - NEARER * i64::from(SUB_BLOCK_UNITS);
    // When nothing was left out, it is not a matter of looking farther.
    if search.cut && (search.places.get(best)).is_some_and(|best| best.left <= nearer) {
        Found::Part(search.way(best))
    } else {
        Found::Nowhere
    }
}

struct Search<'a> {
    around: &'a Around<'a>,
    goal: Goal,
    most: usize,
    region: (ChunkPos, ChunkPos),
    least: i64,
    places: Vec<Place>,
    /// By where the feet are.
    known: BTreeMap<(i32, i32, i32), usize>,
    /// By what the whole way costs at least, then by how far is left.
    next: BinaryHeap<Reverse<(i64, i64, usize)>>,
    /// Some places were left out, there being too many or too far.
    cut: bool,
}

impl Search<'_> {
    /// `at` is come to from the place `from` for `cost` in all.
    fn add(&mut self, at: Reached, from: usize, cost: i64) {
        let feet = (at.feet.x, at.feet.y, at.feet.z);
        let index = match self.known.get(&feet) {
            Some(&index) => {
                let Some(place) = self.places.get_mut(index) else {
                    return;
                };
                if place.done || place.cost <= cost {
                    return;
                }
                (place.cost, place.from, place.at) = (cost, from, at);
                index
            }
            None if self.places.len() >= self.most => {
                self.cut = true;
                return;
            }
            None => {
                let index = self.places.len();
                self.places.push(Place {
                    at,
                    cost,
                    from,
                    left: self.goal.left(at.feet),
                    done: false,
                });
                self.known.insert(feet, index);
                index
            }
        };
        let left = self.goal.left(at.feet);
        self.next
            .push(Reverse((cost + left * self.least, left, index)));
    }

    /// Adds the places beside `at`, the place `index`; `start` is where the search began.
    fn look_from(&mut self, index: usize, at: Reached, start: SubBlockPos) {
        let middle = middle_of(at.feet);
        // From where it is, the middle of its own cell first: from there on, middles only.
        if (at.feet.x, at.feet.z) != middle {
            self.go(index, at, middle, start);
        }
        let flat = BESIDE.map(|(x, z)| {
            let to = beside(middle, (x, z));
            let reached = self.go(index, at, to, start);
            reached.is_some_and(|there| !there.jumps && there.feet.y == at.feet.y)
        });
        // Across, where the two beside are as flat: never through a corner.
        let turned = BESIDE
            .iter()
            .cycle()
            .skip(1)
            .zip(flat.iter().cycle().skip(1));
        for (((x, z), flat), ((aside_x, aside_z), next_flat)) in BESIDE.iter().zip(flat).zip(turned)
        {
            if flat && *next_flat {
                let across = (x + aside_x, z + aside_z);
                self.go(index, at, beside(middle, across), start);
            }
        }
    }

    /// Goes from `at`, the place `index`, to `(x, z)`: where it comes to be, if it can.
    fn go(
        &mut self,
        index: usize,
        at: Reached,
        (x, z): (i32, i32),
        start: SubBlockPos,
    ) -> Option<Reached> {
        let farthest = i64::from(FARTHEST * SUB_BLOCK_UNITS);
        let far = |one: i32, other: i32| (i64::from(one) - i64::from(other)).abs() > farthest;
        let chunk = SubBlockPos { x, z, ..at.feet }.block().chunk();
        let (low, high) = self.region;
        let read = (low.x..=high.x).contains(&chunk.x) && (low.z..=high.z).contains(&chunk.z);
        if !read || far(x, start.x) || far(z, start.z) {
            self.cut = true;
            return None;
        }
        let by = (x - at.feet.x, z - at.feet.z);
        let reached = self.around.reaches(at.feet, at.wet, by).ok()?;
        let ground = match self.around.likes(reached.feet) {
            Liking::Likes => LIKED,
            Liking::Goes => ORDINARY,
            Liking::Avoids => AVOIDED,
        };
        let mut price = ground;
        if reached.jumps {
            price += JUMP;
        }
        if reached.wet == Wet::Swims {
            price += SWIM;
        }
        if let Goal::Away { from, .. } = self.goal
            && apart(from, reached.feet) < TOO_NEAR
        {
            price += NEAR;
        }
        let before = self.places.get(index)?.cost;
        self.add(
            reached,
            index,
            before + aside(at.feet, reached.feet) * price,
        );
        Some(reached)
    }

    /// The places from the first to the one `to`, those on a straight way between two others left out.
    fn way(&self, to: usize) -> Vec<SubBlockPos> {
        let mut way = Vec::new();
        let mut index = to;
        // The first is where it is already.
        while index != 0
            && let Some(place) = self.places.get(index)
        {
            way.push(place.at);
            index = place.from;
        }
        way.extend(self.places.first().map(|first| first.at));
        way.reverse();
        let mut straight = Vec::new();
        let mut from = 0;
        while from + 1 < way.len() {
            let farthest = (from + LONGEST_LINE).min(way.len() - 1);
            let to = (from + 2..=farthest)
                .rev()
                .find(|&to| self.is_straight(way.get(from..=to).unwrap_or_default()))
                .unwrap_or(from + 1);
            straight.extend(way.get(to).map(|place| place.feet));
            from = to;
        }
        straight
    }

    /// Whether the last of `way` is come to straight from the first, all of it on ground of one liking: a way
    /// that was gone out of for its ground is not cut short.
    fn is_straight(&self, way: &[Reached]) -> bool {
        let (Some(first), Some(last)) = (way.first(), way.last()) else {
            return false;
        };
        // On flat ground only: what is jumped or gone down has its own place.
        let flat = |place: &Reached| place.feet.y == first.feet.y && place.wet == Wet::Dry;
        if !way.iter().all(flat) {
            return false;
        }
        let rank = |feet| match self.around.likes(feet) {
            Liking::Likes => 0,
            Liking::Goes => 1,
            Liking::Avoids => 2,
        };
        let worst = rank(last.feet);
        // What it leaves is behind it.
        if (way.iter().skip(1)).any(|place| rank(place.feet) != worst) {
            return false;
        }
        let (x, z) = (last.feet.x - first.feet.x, last.feet.z - first.feet.z);
        // Half a block at a time, about.
        let steps = (x.abs().max(z.abs()) / (SUB_BLOCK_UNITS / 2)).max(1);
        let mut at = *first;
        for step in 1..=steps {
            // Whole each time: what is rounded does not add up.
            let part = |of: i32| (i64::from(of) * i64::from(step) / i64::from(steps)) as i32;
            let by = (
                first.feet.x + part(x) - at.feet.x,
                first.feet.z + part(z) - at.feet.z,
            );
            match self.around.reaches(at.feet, at.wet, by) {
                Ok(reached) if flat(&reached) && !reached.jumps && rank(reached.feet) <= worst => {
                    at = reached;
                }
                _ => return false,
            }
        }
        true
    }
}

/// The middle of the cell `(x, z)` cells from the one of the middle `of`.
fn beside(of: (i32, i32), (x, z): (i32, i32)) -> (i32, i32) {
    (
        of.0.saturating_add(x * SUB_BLOCK_UNITS),
        of.1.saturating_add(z * SUB_BLOCK_UNITS),
    )
}

/// The middle of the cell of `feet`, on the ground.
fn middle_of(feet: SubBlockPos) -> (i32, i32) {
    let corner = SubBlockPos::from_block(feet.block());
    let half = SUB_BLOCK_UNITS / 2;
    (corner.x + half, corner.z + half)
}

#[cfg(test)]
mod tests;
