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
//! Tables are shared by every client. Nearest-first ones come from a process-wide memo
//! ([`Order::plain`], built for every reachable radius at start-up). View-aware ones come
//! from [`ViewTables`], whose builds per tick and total memory have hard caps whatever the
//! clients send (their view distance and heading pick the table): past a cap a client keeps
//! the order it has. At the code ceilings (`R = 32`, `H = 16`, 16 layers below) a table holds
//! about 158,000 offsets of 3 bytes; at `R = 32`, `H = 4`, about 29,000 (55,000 with the
//! default 8 layers below).

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use game_sim::{cos_q16, sin_q16};
use game_voxel::ChunkPos;

use super::interest::Interest;

/// An offset from the centre chunk, `[dx, dy, dz]`: each fits an `i8`, since the radius is at
/// most `MAX_STREAMING_RADIUS` (32) and the half-height plus the layers below
/// `MAX_HALF_HEIGHT + MAX_BELOW` (32).
pub(crate) type Offset = [i8; 3];

/// Horizontal directions with a precomputed order: 16 sectors of 22.5°. Finer would cost more
/// tables (memory, a sort each at first use) for a difference nobody sees in which chunks
/// come first.
pub(crate) const SECTORS: u8 = 16;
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
/// Nearest-first tables the process-wide memo keeps when nobody uses them: more than the
/// shapes a server's clients can reach (31 radii times the layers below a cylinder may take,
/// at most 5 steps of `stream::BELOW_STEP` up to `MAX_BELOW`), so neither stepping the view
/// distance nor flying up and down ever sorts again; the rest (other half-heights: tests,
/// several servers in one process) goes least recently used first.
const SPARE_TABLES: usize = 176;
// Every reachable shape fits (review): 31 radii times the values of the layers below.
const _: () = assert!(
    SPARE_TABLES
        >= (super::MAX_STREAMING_RADIUS as usize - 1)
            * (super::MAX_BELOW / super::stream::BELOW_STEP + 1) as usize
);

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
pub(crate) fn sector_of(yaw: u16) -> u8 {
    let sector = (u32::from(yaw) + SECTOR_WIDTH / 2) / SECTOR_WIDTH % u32::from(SECTORS);
    u8::try_from(sector).unwrap_or(0)
}

/// The sector to use for `yaw` when `current` is in use: `current` while the yaw stays within
/// its edges plus the hysteresis, else [`sector_of`].
pub(crate) fn next_sector(current: Option<u8>, yaw: u16) -> u8 {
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
pub(crate) fn rank(offset: [i64; 3], view: View) -> u64 {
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

/// Tables keyed by `(radius, half-height, layers below, view)`, with the use counter of their
/// last use.
type Memo = BTreeMap<(i32, i32, i32, View), (Order, u64)>;

/// Drops the least recently used table nobody holds any more (only the memo's `Arc` left).
/// Deterministic: the use counter, then the key. Returns its offsets, or `None` if every
/// table is in use.
fn evict_unused(tables: &mut Memo) -> Option<usize> {
    let unused = tables
        .iter()
        .filter(|(_, (order, _))| Arc::strong_count(&order.0) == 1)
        .min_by_key(|&(key, &(_, last_use))| (last_use, *key))
        .map(|(key, _)| *key)?;
    tables.remove(&unused).map(|(order, _)| order.entries())
}

impl Order {
    /// The nearest-first order ([`View::NONE`]) of `interest`'s cylinder, from a process-wide
    /// memo (built at its first use: one sort, about a millisecond at radius 32). Clients
    /// reach only the shapes `(2..=cap, streaming_half_height)`, and `stream::plugin` builds
    /// them all at start-up (`warm_send_orders`), so a client's request never triggers a
    /// build on the tick; the memo keeps every shape in use and at most `SPARE_TABLES`
    /// others (~4 MB for all 31 radii at `H = 4` with the default layers below, about 22 MB
    /// at the code ceilings).
    pub fn plain(interest: Interest) -> Self {
        static MEMO: LazyLock<Mutex<(Memo, u64)>> =
            LazyLock::new(|| Mutex::new((BTreeMap::new(), 0)));
        let key = (
            interest.radius(),
            interest.half_height(),
            interest.below(),
            View::NONE,
        );
        // A panic while the lock was held cannot leave a half-built table: entries are
        // inserted whole.
        let mut memo = MEMO.lock().unwrap_or_else(PoisonError::into_inner);
        let (tables, uses) = &mut *memo;
        *uses += 1;
        if let Some((order, last_use)) = tables.get_mut(&key) {
            *last_use = *uses;
            return order.clone();
        }
        while tables.len() >= SPARE_TABLES && evict_unused(tables).is_some() {}
        let order = Self(build(interest, View::NONE).into());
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

/// Code ceiling of view-aware table builds per server tick, all clients together (each one
/// sort of the cylinder: ~1.5 ms at `R = 32`, `H = 4`, ~5 ms at `H = 16`). Clients choose the
/// key of a table (their view distance and heading), so without it a few clients could make
/// every tick sort; with it, a client whose table is not built yet keeps its current order
/// (or the nearest-first one) and gets the sector at a later tick.
pub(crate) const MAX_VIEW_TABLE_BUILDS_PER_TICK: usize = 1;
/// Code ceiling of the memory of every view-aware table together, those in use included
/// (16 MiB: ~190 tables at `R = 32`, `H = 4`, ~50 at `H = 16`, so every sector of a few radii).
/// Full: the least recently used table nobody holds goes; if all are in use, the client
/// keeps the nearest-first order.
pub(crate) const MAX_VIEW_TABLE_BYTES: usize = 16 * 1024 * 1024;

/// The view-aware tables (one per cylinder shape and heading sector), shared by every
/// client of a server, with hard bounds on what clients can make it do: at most
/// `max_builds` builds per tick ([`Self::begin_tick`]) and `max_bytes` of tables in all
/// (in use or not). Beyond either, [`Self::get`] answers `None` and the caller falls back
/// (INV-02: no unbounded work triggered by a client). Plain logic: the server holds it in the
/// `SendOrders` resource.
#[derive(Debug)]
pub struct ViewTables {
    tables: Memo,
    uses: u64,
    /// Offsets held by `tables`, times the size of one.
    bytes: usize,
    builds_this_tick: usize,
    max_builds: usize,
    max_bytes: usize,
    /// Tables built since start-up.
    pub builds: u64,
    /// Requests answered `None` (a cap reached) since start-up.
    pub refused: u64,
}

impl Default for ViewTables {
    /// The code ceilings, [`MAX_VIEW_TABLE_BUILDS_PER_TICK`] and [`MAX_VIEW_TABLE_BYTES`].
    fn default() -> Self {
        Self::with_caps(MAX_VIEW_TABLE_BUILDS_PER_TICK, MAX_VIEW_TABLE_BYTES)
    }
}

impl ViewTables {
    /// At most `max_builds` builds per tick and `max_bytes` of tables (both at most the code
    /// ceilings, so a smaller value only makes it stricter).
    pub fn with_caps(max_builds: usize, max_bytes: usize) -> Self {
        Self {
            tables: BTreeMap::new(),
            uses: 0,
            bytes: 0,
            builds_this_tick: 0,
            max_builds: max_builds.min(MAX_VIEW_TABLE_BUILDS_PER_TICK),
            max_bytes: max_bytes.min(MAX_VIEW_TABLE_BYTES),
            builds: 0,
            refused: 0,
        }
    }

    /// A new server tick: the build budget is full again.
    pub fn begin_tick(&mut self) {
        self.builds_this_tick = 0;
    }

    /// Bytes of every table held, in use or not (never above the cap).
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Tables built during this tick (never above the cap).
    pub fn builds_this_tick(&self) -> usize {
        self.builds_this_tick
    }

    /// The order of `interest`'s cylinder under `view`. Nearest first ([`View::NONE`]):
    /// always, from [`Order::plain`]. A heading sector: the shared table if it exists, else
    /// built if this tick's build budget and the memory cap allow (evicting the least
    /// recently used tables nobody holds), else `None`: keep the order you have.
    pub fn get(&mut self, interest: Interest, view: View) -> Option<Order> {
        if view.sector().is_none() {
            return Some(Order::plain(interest));
        }
        self.uses += 1;
        let key = (
            interest.radius(),
            interest.half_height(),
            interest.below(),
            view,
        );
        if let Some((order, last_use)) = self.tables.get_mut(&key) {
            *last_use = self.uses;
            return Some(order.clone());
        }
        if self.builds_this_tick >= self.max_builds {
            self.refused = self.refused.saturating_add(1);
            return None;
        }
        // Every view holds the same offsets as the plain order: the size is known first.
        let size = Order::plain(interest).entries() * size_of::<Offset>();
        while self.bytes + size > self.max_bytes {
            let Some(freed) = evict_unused(&mut self.tables) else {
                self.refused = self.refused.saturating_add(1);
                return None;
            };
            self.bytes -= freed * size_of::<Offset>();
        }
        let order = Order(build(interest, view).into());
        self.tables.insert(key, (order.clone(), self.uses));
        self.bytes += size;
        self.builds_this_tick += 1;
        self.builds = self.builds.saturating_add(1);
        Some(order)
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

/// Every offset of the cylinder (`dx² + dz² <= R²`, `-(H + below) <= dy <= H`), sorted by [`rank`], then
/// squared distance, then offset: the one sort a cylinder shape and view ever cost.
fn build(interest: Interest, view: View) -> Vec<Offset> {
    let (r, h, below) = (interest.radius(), interest.half_height(), interest.below());
    let r2 = r * r;
    let mut offsets: Vec<(u64, i32, Offset)> = Vec::new();
    for dx in -r..=r {
        for dy in -(h + below)..=h {
            for dz in -r..=r {
                let horizontal = dx * dx + dz * dz;
                if horizontal > r2 {
                    continue;
                }
                // Within ±32 by `Interest`'s bounds (half-height plus layers below at most 32):
                // the conversions never fail.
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
mod tests;
