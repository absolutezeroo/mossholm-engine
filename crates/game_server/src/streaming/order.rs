//! Precomputed send orders: the offsets of an interest cylinder, sorted once per cylinder
//! shape, so that a centre change costs no sort (`ClientChunks` walks a table from a cursor).
//!
//! Why one table serves every centre: the queue is sorted by `(d², ChunkPos)` of
//! `centre + offset`. The squared distance depends on the offset only, and adding the same
//! centre to two offsets keeps their lexicographic order (`ChunkPos` orders by x, then y, then
//! z), so that order is the order `(d², offset)` translated. Skipping the positions outside
//! the world (and the overflowing ones, which are outside too) then gives exactly the queue a
//! full visit and sort around that centre would (`tests::the_table_order_is_the_full_sort`).
//!
//! Tables are shared by every client through a small process-wide memo: a pure function of
//! the cylinder, no observable state. At the code ceilings (`R = 32`, `H = 16`) a table holds
//! about 106,000 offsets of 3 bytes.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use game_voxel::ChunkPos;

use super::interest::Interest;

/// An offset from the centre chunk, `[dx, dy, dz]`: each fits an `i8`, since the radius and the
/// half-height are at most `MAX_STREAMING_RADIUS` (32) and `MAX_HALF_HEIGHT` (16).
pub type Offset = [i8; 3];

/// Tables kept by the memo beyond those still in use: enough for every radius a client steps
/// through with the view distance keys, few enough to stay small (each at most ~320 KB).
const SPARE_TABLES: usize = 8;

/// A send order: the offsets of a cylinder, nearest first. Cheap to clone (an `Arc`).
#[derive(Clone, PartialEq, Eq)]
pub struct Order(Arc<[Offset]>);

impl Order {
    /// The order of `interest`'s cylinder, from the memo (built at its first use).
    pub fn of(interest: Interest) -> Self {
        static MEMO: LazyLock<Mutex<BTreeMap<(i32, i32), Order>>> =
            LazyLock::new(|| Mutex::new(BTreeMap::new()));
        let key = (interest.radius(), interest.half_height());
        // A panic while the lock was held cannot leave a half-built table: entries are
        // inserted whole.
        let mut memo = MEMO.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(order) = memo.get(&key) {
            return order.clone();
        }
        // Bounded: drop the tables nobody holds any more (only the memo's `Arc` left) once
        // there are too many. Deterministic: keys in order.
        if memo.len() >= SPARE_TABLES {
            memo.retain(|_, order| Arc::strong_count(&order.0) > 1);
        }
        let order = Self(build(interest).into());
        memo.insert(key, order.clone());
        order
    }

    /// Offsets in the table (world bounds ignored).
    pub fn entries(&self) -> usize {
        self.0.len()
    }

    /// The position of entry `i` around `centre`: `None` past the end, `Some(None)` when it
    /// overflows `i32` (always outside the world).
    pub fn at(&self, centre: ChunkPos, i: usize) -> Option<Option<ChunkPos>> {
        self.0.get(i).map(|&offset| translate(centre, offset))
    }

    /// The positions of the table around `centre` that are in the world, in order.
    pub fn around(&self, centre: ChunkPos) -> impl Iterator<Item = ChunkPos> + '_ {
        self.0
            .iter()
            .filter_map(move |&offset| translate(centre, offset))
            .filter(|pos| pos.is_in_world())
    }
}

impl fmt::Debug for Order {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Order({} offsets)", self.0.len())
    }
}

/// `centre + offset`, or `None` if a coordinate overflows.
fn translate(centre: ChunkPos, [dx, dy, dz]: Offset) -> Option<ChunkPos> {
    Some(ChunkPos::new(
        centre.x.checked_add(i32::from(dx))?,
        centre.y.checked_add(i32::from(dy))?,
        centre.z.checked_add(i32::from(dz))?,
    ))
}

/// Every offset of the cylinder (`dx² + dz² <= R²`, `|dy| <= H`), sorted by squared distance
/// then by offset: the one sort a cylinder shape ever costs.
fn build(interest: Interest) -> Vec<Offset> {
    let (r, h) = (interest.radius(), interest.half_height());
    let r2 = r * r;
    let mut offsets: Vec<(i32, Offset)> = Vec::new();
    for dx in -r..=r {
        for dy in -h..=h {
            for dz in -r..=r {
                let horizontal = dx * dx + dz * dz;
                if horizontal > r2 {
                    continue;
                }
                // Within ±32 by `Interest::new`'s bounds: the conversions never fail.
                let (Ok(x), Ok(y), Ok(z)) = (i8::try_from(dx), i8::try_from(dy), i8::try_from(dz))
                else {
                    continue;
                };
                offsets.push((horizontal + dy * dy, [x, y, z]));
            }
        }
    }
    offsets.sort_unstable();
    offsets.into_iter().map(|(_, offset)| offset).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::streaming::interest::{MAX_HALF_HEIGHT, MAX_STREAMING_RADIUS, distance_squared};

    /// What `Interest::wanted` did before the tables: visit the whole box around the centre,
    /// keep the cylinder, sort by `(d², ChunkPos)`.
    fn full_sort(interest: Interest, centre: ChunkPos) -> Vec<ChunkPos> {
        let (r, h) = (interest.radius(), interest.half_height());
        let mut chunks = Vec::new();
        for dy in -h..=h {
            for dz in -r..=r {
                for dx in -r..=r {
                    let pos = ChunkPos::new(
                        centre.x.saturating_add(dx),
                        centre.y.saturating_add(dy),
                        centre.z.saturating_add(dz),
                    );
                    if interest.contains(centre, pos) {
                        chunks.push(pos);
                    }
                }
            }
        }
        chunks.sort_unstable_by_key(|&pos| (distance_squared(centre, pos), pos));
        chunks
    }

    /// The stage 2 guarantee (`research_notes/Rendering performance/view_distance_scaling.md`):
    /// the table walked around any centre is the old full sort, entry for entry, for several
    /// radii (the code ceilings included) and centres (the origin, negative coordinates, next
    /// to the world's bounds, outside the world, at the ends of `i32`).
    #[test]
    fn the_table_order_is_the_full_sort() {
        let centres = [
            ChunkPos::new(0, 0, 0),
            ChunkPos::new(-7, 3, 12),
            ChunkPos::new(1023, -15, -1024),
            ChunkPos::new(-1024, 15, 1020),
            ChunkPos::new(5000, 0, 0),
            ChunkPos::new(i32::MAX, i32::MIN, i32::MAX),
        ];
        let shapes = [
            (2, 1),
            (3, 2),
            (8, 4),
            (13, 5),
            (MAX_STREAMING_RADIUS, 4),
            (MAX_STREAMING_RADIUS, MAX_HALF_HEIGHT),
        ];
        for (r, h) in shapes {
            let interest = Interest::new(r, h).unwrap();
            for centre in centres {
                let table: Vec<ChunkPos> = Order::of(interest).around(centre).collect();
                assert_eq!(
                    table,
                    full_sort(interest, centre),
                    "R {r}, H {h}, {centre:?}"
                );
            }
        }
    }

    /// One table per shape, shared; one still in use survives the memo's clean-up.
    #[test]
    fn tables_are_shared_and_kept_while_in_use() {
        let a = Order::of(Interest::new(5, 2).unwrap());
        let b = Order::of(Interest::new(5, 2).unwrap());
        assert!(Arc::ptr_eq(&a.0, &b.0), "built once");
        // More shapes than the memo keeps spare: unused ones go, `a` stays.
        for r in 2..=MAX_STREAMING_RADIUS {
            let _ = Order::of(Interest::new(r, 1).unwrap());
        }
        assert!(Arc::ptr_eq(
            &a.0,
            &Order::of(Interest::new(5, 2).unwrap()).0
        ));
    }
}
