//! Precomputed send orders: the offsets of an interest cylinder, sorted once per cylinder
//! shape and view sector, so that neither a centre change nor a turn costs a sort
//! (`ClientChunks` walks a table from a cursor).
//!
//! Why one table serves every centre: the queue is sorted by a key of the offset from the
//! centre, then by `ChunkPos`. Adding the same centre to two offsets keeps their lexicographic
//! order (`ChunkPos` orders by x, then y, then z), so that order is the order `(key, offset)`
//! translated. Skipping the positions outside the world (and the overflowing ones, which are
//! outside too) gives exactly the queue a full visit and sort around that centre would
//! (`tests::the_table_order_is_the_full_sort`).
//!
//! The key ([`rank`]) is the squared distance, scaled down for chunks in front of the
//! player (stage 6 of `research_notes/Rendering performance/view_distance_scaling.md`, the
//! server twin of the client's `meshing::ViewPoint`): `d² × (1 − b × max(0, cos θ))²`, θ the
//! angle between the player's horizontal heading and the direction to the chunk, `b` the
//! server's `streaming_view_bonus`. All in integers (Q16 trig tables of `game_sim`, `isqrt`),
//! so the order is the same on every machine. The heading is quantized into [`SECTORS`]
//! sectors, each with its own table; without a heading, or with no bonus, the key is the plain
//! squared distance (the order before stage 6). The order changes, never the set: every
//! sector's table holds the same offsets.
//!
//! Tables are shared by every client through a small process-wide memo (least recently used
//! out first, those in use never): a pure function of the cylinder and the view, no observable
//! state. At the code ceilings (`R = 32`, `H = 16`) a table holds about 106,000 offsets of 3
//! bytes; at `R = 32`, `H = 4`, about 29,000.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use game_sim::{cos_q16, sin_q16};
use game_voxel::ChunkPos;

use super::interest::Interest;

/// An offset from the centre chunk, `[dx, dy, dz]`: each fits an `i8`, since the radius and the
/// half-height are at most `MAX_STREAMING_RADIUS` (32) and `MAX_HALF_HEIGHT` (16).
pub type Offset = [i8; 3];

/// Horizontal directions with a precomputed order: 16 sectors of 22.5°. Finer would cost more
/// tables (memory, a sort each at first use) for a difference nobody sees in which chunks
/// come first.
pub const SECTORS: u8 = 16;
/// Yaw units (the whole `u16` range is one turn) per sector.
const SECTOR_WIDTH: u32 = 65_536 / SECTORS as u32;
/// How far past a sector's edge the yaw must go before the sector changes: a quarter sector
/// (5.6°), so a heading wavering on an edge does not flip the order back and forth. Part of
/// the sector scheme, not a tuning knob: the rate of sector changes is bounded by
/// `ChunkStream`'s cooldown anyway.
const SECTOR_HYSTERESIS: u32 = SECTOR_WIDTH / 4;
/// Highest view bonus, in percent: at 100 a chunk straight ahead would rank at distance 0
/// whatever its distance (the client's `meshing::MAX_VIEW_BONUS` is the same 0.9).
pub const MAX_VIEW_BONUS: u8 = 90;
/// Tables the memo keeps when nobody uses them: every sector of two radii, plus a few, so a
/// player turning around or stepping the view distance back and forth sorts nothing again.
/// At most ~5 MB at `R = 32`, `H = 4`.
const SPARE_TABLES: usize = 48;

/// Which way an order favours: a heading sector and a bonus, or none (nearest first).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub struct View {
    sector: Option<u8>,
    bonus: u8,
}

impl View {
    /// Nearest first, no direction preferred.
    pub const NONE: Self = Self {
        sector: None,
        bonus: 0,
    };

    /// Favours `sector` (`0..SECTORS`, wrapped) by `bonus` percent (clamped to
    /// [`MAX_VIEW_BONUS`]); no sector or no bonus is [`View::NONE`], so those share tables.
    pub fn new(sector: Option<u8>, bonus: u8) -> Self {
        let bonus = bonus.min(MAX_VIEW_BONUS);
        match sector {
            Some(sector) if bonus > 0 => Self {
                sector: Some(sector % SECTORS),
                bonus,
            },
            _ => Self::NONE,
        }
    }

    pub fn sector(self) -> Option<u8> {
        self.sector
    }

    /// The sector's centre direction, horizontal, in Q16 (`(x, z)`, length 65,536 within one
    /// unit): `(-sin, -cos)` of its yaw, as `game_sim` turns a yaw into a direction.
    fn forward(self) -> Option<(i64, i64)> {
        let yaw = u16::from(self.sector?).wrapping_mul(SECTOR_WIDTH as u16);
        Some((-i64::from(sin_q16(yaw)), -i64::from(cos_q16(yaw))))
    }
}

/// The sector of `yaw` (1/65,536 of a turn, `MoveInput::yaw`): the one whose centre is
/// nearest.
pub fn sector_of(yaw: u16) -> u8 {
    let sector = (u32::from(yaw) + SECTOR_WIDTH / 2) / SECTOR_WIDTH % u32::from(SECTORS);
    u8::try_from(sector).unwrap_or(0)
}

/// The sector to use for `yaw` when `current` is in use: `current` while the yaw stays within
/// its edges plus the hysteresis, else [`sector_of`].
pub fn next_sector(current: Option<u8>, yaw: u16) -> u8 {
    if let Some(sector) = current {
        let centre = u16::from(sector % SECTORS).wrapping_mul(SECTOR_WIDTH as u16);
        let gap = u32::from(yaw.wrapping_sub(centre));
        let gap = gap.min(65_536 - gap);
        if gap <= SECTOR_WIDTH / 2 + SECTOR_HYSTERESIS {
            return sector;
        }
    }
    sector_of(yaw)
}

/// The sort key of a chunk at `offset` from the centre under `view`, lowest first: the
/// squared distance scaled by `(1 − bonus × max(0, cos θ))²`, in units of 2⁻³² chunk².
/// With [`View::NONE`] it grows with the squared distance alone (strictly: distinct squared
/// distances in the cylinder never share a key), so the order is nearest first. Ties are
/// broken by the squared distance, then the offset (the tables) or the position
/// (generation). Total for every offset (saturates far beyond any cylinder).
pub fn rank(offset: [i64; 3], view: View) -> u64 {
    let [dx, dy, dz] = offset;
    let squared = dx
        .saturating_mul(dx)
        .saturating_add(dy.saturating_mul(dy))
        .saturating_add(dz.saturating_mul(dz));
    // |d| in Q16, exact to one unit: strictly increasing with the squared distance for the
    // squared distances of a cylinder (consecutive integers up to 2,304 are more than one
    // unit apart once scaled by 65,536).
    let length = (u128::from(squared.unsigned_abs()) << 32).isqrt();
    let ahead = match view.forward() {
        Some((fx, fz)) => {
            // `cos θ × |d|` in Q16: the horizontal heading has no vertical part.
            let dot = i128::from(dx) * i128::from(fx) + i128::from(dz) * i128::from(fz);
            u128::try_from(dot).unwrap_or(0) * u128::from(view.bonus) / 100
        }
        None => 0,
    };
    let scaled = length.saturating_sub(ahead);
    u64::try_from(scaled.saturating_mul(scaled)).unwrap_or(u64::MAX)
}

/// A send order: the offsets of a cylinder, first to send first. Cheap to clone (an `Arc`).
#[derive(Clone, PartialEq, Eq)]
pub struct Order(Arc<[Offset]>);

/// The memo: tables by `(radius, half-height, view)`, with the use counter of their last use.
type Memo = BTreeMap<(i32, i32, View), (Order, u64)>;

impl Order {
    /// The order of `interest`'s cylinder under `view`, from the memo (built at its first
    /// use: one sort, about a millisecond at radius 32).
    pub fn of(interest: Interest, view: View) -> Self {
        static MEMO: LazyLock<Mutex<(Memo, u64)>> =
            LazyLock::new(|| Mutex::new((BTreeMap::new(), 0)));
        let key = (interest.radius(), interest.half_height(), view);
        // A panic while the lock was held cannot leave a half-built table: entries are
        // inserted whole.
        let mut memo = MEMO.lock().unwrap_or_else(PoisonError::into_inner);
        let (tables, uses) = &mut *memo;
        *uses += 1;
        if let Some((order, last_use)) = tables.get_mut(&key) {
            *last_use = *uses;
            return order.clone();
        }
        // Bounded: past the spare count, drop the least recently used table nobody holds any
        // more (only the memo's `Arc` left). Deterministic: the use counter, then the key.
        while tables.len() >= SPARE_TABLES {
            let unused = tables
                .iter()
                .filter(|(_, (order, _))| Arc::strong_count(&order.0) == 1)
                .min_by_key(|&(key, &(_, last_use))| (last_use, *key))
                .map(|(key, _)| *key);
            let Some(unused) = unused else {
                break;
            };
            tables.remove(&unused);
        }
        let order = Self(build(interest, view).into());
        tables.insert(key, (order.clone(), *uses));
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

    /// Whether both are the same shared table (not a copy).
    #[cfg(test)]
    pub fn same_table(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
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

/// Every offset of the cylinder (`dx² + dz² <= R²`, `|dy| <= H`), sorted by [`rank`], then
/// squared distance, then offset: the one sort a cylinder shape and view ever cost.
fn build(interest: Interest, view: View) -> Vec<Offset> {
    let (r, h) = (interest.radius(), interest.half_height());
    let r2 = r * r;
    let mut offsets: Vec<(u64, i32, Offset)> = Vec::new();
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
                let key = rank([dx, dy, dz].map(i64::from), view);
                offsets.push((key, horizontal + dy * dy, [x, y, z]));
            }
        }
    }
    offsets.sort_unstable();
    offsets.into_iter().map(|(_, _, offset)| offset).collect()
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
                let table: Vec<ChunkPos> = Order::of(interest, View::NONE).around(centre).collect();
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
        let a = Order::of(Interest::new(5, 2).unwrap(), View::NONE);
        let b = Order::of(Interest::new(5, 2).unwrap(), View::NONE);
        assert!(Arc::ptr_eq(&a.0, &b.0), "built once");
        // More shapes than the memo keeps spare: unused ones go, `a` stays.
        for r in 2..=MAX_STREAMING_RADIUS {
            for h in 1..=2 {
                let _ = Order::of(Interest::new(r, h).unwrap(), View::NONE);
            }
        }
        assert!(Arc::ptr_eq(
            &a.0,
            &Order::of(Interest::new(5, 2).unwrap(), View::NONE).0
        ));
    }

    /// Yaw of the centre of `sector`.
    fn yaw(sector: u8) -> u16 {
        u16::from(sector) * 4096
    }

    #[test]
    fn sectors_follow_the_yaw_with_hysteresis() {
        assert_eq!(sector_of(0), 0);
        assert_eq!(sector_of(2047), 0);
        assert_eq!(sector_of(2048), 1);
        assert_eq!(sector_of(u16::MAX), 0, "wraps: just before a full turn");
        assert_eq!(sector_of(yaw(15)), 15);
        // Kept up to a quarter sector past its edge (2,048 + 1,024 units from its centre).
        assert_eq!(next_sector(Some(0), 3072), 0);
        assert_eq!(next_sector(Some(0), 3073), 1);
        assert_eq!(next_sector(Some(0), 0u16.wrapping_sub(3072)), 0, "across 0");
        assert_eq!(next_sector(Some(0), 0u16.wrapping_sub(3073)), 15);
        assert_eq!(next_sector(Some(3), yaw(9)), 9, "a turn around");
        assert_eq!(next_sector(None, 2047), 0);
    }

    /// Without a heading the key is the squared distance's order; with one, a chunk ahead
    /// comes before one at the same distance behind or at the side, the player's chunk first.
    #[test]
    fn chunks_ahead_rank_first() {
        let none = View::NONE;
        assert!(rank([0, 0, 0], none) < rank([1, 0, 0], none));
        assert!(rank([2, 0, 0], none) < rank([2, 1, 0], none));
        assert_eq!(rank([3, 0, 0], none), rank([0, 0, -3], none));
        // Sector 0 faces -Z (yaw 0, as `game_sim`'s movement).
        let north = View::new(Some(0), 50);
        let (ahead, behind, side) = ([0, 0, -4], [0, 0, 4], [4, 0, 0]);
        assert!(rank(ahead, north) < rank(side, north));
        assert_eq!(
            rank(side, north),
            rank(behind, north),
            "no bonus at a right angle"
        );
        assert_eq!(rank(behind, north), rank(behind, none));
        // Straight ahead at half strength: as if half as far (4 chunks rank as 2).
        let close = rank([0, 0, -2], none);
        assert!(
            rank(ahead, north).abs_diff(close) < close / 1000,
            "{}",
            rank(ahead, north)
        );
        assert_eq!(rank([0, 0, 0], north), 0);
        // Sector 4 faces -X (a quarter turn counter-clockwise seen from above).
        let west = View::new(Some(4), 50);
        assert!(rank([-4, 0, 0], west) < rank([0, 0, -4], west));
        // No bonus or no sector: the plain order, one shared table.
        assert_eq!(View::new(Some(3), 0), View::NONE);
        assert_eq!(View::new(None, 50), View::NONE);
        assert_eq!(View::new(Some(17), 200), View::new(Some(1), MAX_VIEW_BONUS));
    }

    /// Every sector's table holds the cylinder's offsets, each once (the order changes, never
    /// the set: nothing behind is dropped), sorted by its key; building again gives the same
    /// table (deterministic).
    #[test]
    fn view_tables_reorder_the_same_offsets() {
        let interest = Interest::new(9, 3).unwrap();
        let mut plain: Vec<Offset> = build(interest, View::NONE);
        plain.sort_unstable();
        for sector in 0..SECTORS {
            let view = View::new(Some(sector), 50);
            let table = build(interest, view);
            assert_eq!(table, build(interest, view), "deterministic");
            let key = |o: &Offset| {
                let o = o.map(i64::from);
                (rank(o, view), o[0] * o[0] + o[1] * o[1] + o[2] * o[2], o)
            };
            assert!(table.is_sorted_by_key(key), "sector {sector}");
            let mut set = table.clone();
            set.sort_unstable();
            assert_eq!(set, plain, "sector {sector}");
            assert_eq!(table.first(), Some(&[0, 0, 0]));
        }
    }
}
