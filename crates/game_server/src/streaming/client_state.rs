//! What one client has, is receiving and still needs, and the in-flight window.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;

use game_voxel::{ChunkPos, ChunkRevision};

use super::interest::{Interest, offset};
use super::order::{MAX_VIEW_BONUS, Order, View, ViewTables, next_sector, rank};

/// Chunks sent but not yet acknowledged, at most (ADR 0014 starting value, to measure).
pub const DEFAULT_WINDOW: usize = 32;

/// Code ceiling of the window (server setting `streaming_window`): at most 64 KiB per chunk
/// message, so at most 16 MiB in flight per honest client. The window is a flow-control hint
/// (a client can ack what it never received); the per-link byte budget of `ChunkStream` is
/// the bound that does not depend on the client.
pub const MAX_WINDOW: usize = 256;

/// Whether the server can send a chunk now, as [`ClientChunks::take_next`] asks it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Availability {
    /// Loaded, cached at this revision: send it.
    Ready(ChunkRevision),
    /// Not generated yet (queued for generation or being generated): keep it queued and wait.
    Pending,
    /// The server will never have it (generation failed), or not soon (its loads keep
    /// failing): forget it until the next centre change or [`ClientChunks::queue_again`].
    Missing,
}

/// Where a chunk stands for one client.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ChunkState {
    /// Wanted, not sent yet.
    Queued,
    /// Sent at this revision, not acknowledged yet.
    InFlight(ChunkRevision),
    /// Sent at this revision and acknowledged.
    Sent(ChunkRevision),
}

/// Streaming state of one client: the chunks it should have around its chunk ([`Interest`]),
/// the send queue (nearest first) and the in-flight window.
///
/// The queue is implicit: the cylinder's precomputed order (`Order`, one sorted table per
/// cylinder shape) walked from a cursor, skipping the chunks outside the world, those the
/// client holds (in flight or sent) and those the server does not wait for. A centre change
/// only resets the cursor: no queue is rebuilt or sorted. Its other cost is the unloads: for
/// a move to an adjacent chunk (the usual case), only the part of the retained cylinder the
/// move leaves behind is looked at; a teleport or a new cylinder sweeps the held chunks once.
/// The walks test "held" with one bit (`HeldBits`), so the ~29,000 entries of a radius 32
/// cylinder cost a fraction of a millisecond, once per centre at most.
///
/// Memory is bounded by the interest: the held chunks never exceed the retained cylinder plus
/// the window, the missing ones the cylinder.
#[derive(Clone, Debug)]
pub struct ClientChunks {
    interest: Interest,
    window: usize,
    centre: Option<ChunkPos>,
    /// Every chunk in flight or sent (a chunk unloaded while in flight is not). Never
    /// [`ChunkState::Queued`]: the queue is the walk of `order`.
    chunks: BTreeMap<ChunkPos, ChunkState>,
    /// The keys of `chunks`, as bits, for the walks.
    held: HeldBits,
    /// How strongly the order favours chunks ahead of the player, in percent (0: nearest
    /// first whatever the heading).
    view_bonus: u8,
    /// The heading sector the order favours ([`Self::set_heading`]); `None` before the first
    /// heading.
    view: View,
    /// The send order of `interest`'s cylinder under `view`.
    order: Order,
    /// Every entry of `order` before this index is not queued (outside the world, held, or
    /// missing): the queue's head. Reset to 0 when the centre or the cylinder changes.
    cursor: usize,
    /// Every queued entry of `order` before this index (and after `cursor`) is generated or
    /// being generated ([`Self::next_to_generate`]): the scans resume here.
    generated_up_to: usize,
    /// Queued chunks the server does not have and does not wait for
    /// ([`Availability::Missing`]), forgotten until the next centre change or
    /// [`Self::queue_again`].
    missing: BTreeSet<ChunkPos>,
    /// Sent and not acknowledged, in send order: the channel is ordered, so a cumulative
    /// `ChunkAck { count }` acknowledges the `count` oldest.
    in_flight: VecDeque<ChunkPos>,
    /// How many times each position is in `in_flight`: more than once for a chunk unloaded
    /// while in flight and sent again. An ack asks it whether a later send of the chunk is
    /// still in flight, instead of searching the window. At most a window of entries.
    in_flight_sends: BTreeMap<ChunkPos, usize>,
}

/// Where one tick's walk over the chunks to generate is in a client's order.
#[derive(Clone, Copy, Debug)]
pub struct GenerationScan {
    next: usize,
    /// Queued entries it may still ask about.
    left: usize,
}

/// What entry `i` of the order is for a client.
enum Step {
    /// Past the end of the order.
    End,
    /// Outside the world, held, or missing: not queued.
    Skip,
    /// Queued.
    Queued(ChunkPos),
}

impl ClientChunks {
    /// `window`: chunks in flight at most (clamped to `1..=MAX_WINDOW`).
    pub fn new(interest: Interest, window: usize) -> Self {
        Self {
            interest,
            window: window.clamp(1, MAX_WINDOW),
            centre: None,
            chunks: BTreeMap::new(),
            held: HeldBits::new(interest),
            view_bonus: 0,
            view: View::NONE,
            order: Order::plain(interest),
            cursor: 0,
            generated_up_to: 0,
            missing: BTreeSet::new(),
            in_flight: VecDeque::new(),
            in_flight_sends: BTreeMap::new(),
        }
    }

    /// Favours the chunks ahead of the player by `percent` (clamped to `MAX_VIEW_BONUS`; 0,
    /// the default, keeps nearest first) once [`Self::set_heading`] gives a heading.
    pub fn with_view_bonus(mut self, percent: u8) -> Self {
        self.view_bonus = percent.min(MAX_VIEW_BONUS);
        self
    }

    pub(super) const fn view_bonus(&self) -> u8 {
        self.view_bonus
    }

    /// Follows the player's heading (`MoveInput::yaw`): when its sector changes (with
    /// hysteresis, `order::next_sector`), the order becomes that sector's and the queue
    /// restarts from its first chunk. Returns whether it changed. The sector's table comes
    /// from `tables`, shared; if it does not exist yet and `tables` may not build it now (its
    /// per-tick build budget or memory cap, `ViewTables::get`), nothing changes: the current
    /// order stays and a later call retries. Besides that build, the restart costs a bit test
    /// per held entry of the order. The set queued is unchanged: nothing is unloaded or
    /// dropped, what is behind is only sent later. No effect without a view bonus.
    pub fn set_heading(&mut self, yaw: u16, tables: &mut ViewTables) -> bool {
        if self.view_bonus == 0 {
            return false;
        }
        let sector = next_sector(self.view.sector(), yaw);
        if self.view.sector() == Some(sector) {
            return false;
        }
        let view = View::new(Some(sector), self.view_bonus);
        let Some(order) = tables.get(self.interest, view) else {
            return false;
        };
        self.view = view;
        self.order = order;
        // The missing chunks stay forgotten (the centre did not change).
        self.cursor = 0;
        self.generated_up_to = 0;
        true
    }

    /// The heading sector the order favours, if any.
    pub fn heading_sector(&self) -> Option<u8> {
        self.view.sector()
    }

    /// The sort key of `pos` in this client's order (`order::rank`: the squared distance to the
    /// centre, scaled down ahead of the player). Generation merges the clients' picks by it.
    /// `u64::MAX` without a centre.
    pub fn rank(&self, pos: ChunkPos) -> u64 {
        let Some(centre) = self.centre else {
            return u64::MAX;
        };
        rank(offset(centre, pos), self.view)
    }

    pub fn interest(&self) -> Interest {
        self.interest
    }

    pub fn centre(&self) -> Option<ChunkPos> {
        self.centre
    }

    pub fn state(&self, pos: ChunkPos) -> Option<ChunkState> {
        if let Some(&state) = self.chunks.get(&pos) {
            return Some(state);
        }
        // Not held: queued if wanted and not missing. Such a chunk is never before the
        // cursor: the cursor passes only entries that are skipped, and a held chunk becomes
        // not held only through a centre or cylinder change, which resets the cursor.
        let centre = self.centre?;
        (self.interest.contains(centre, pos) && !self.missing.contains(&pos))
            .then_some(ChunkState::Queued)
    }

    /// Chunks queued. Walks the queue (up to the whole cylinder): for tests and diagnostics,
    /// never per tick.
    pub fn queued_len(&self) -> usize {
        let Some(centre) = self.centre else {
            return 0;
        };
        (self.cursor..self.order.entries())
            .filter(|&i| matches!(self.step(centre, i), Step::Queued(_)))
            .count()
    }

    /// The queue's head and the order's length: how far sending got around this centre, for
    /// the logs (constant time, unlike [`Self::queued_len`]).
    pub fn queue_cursor(&self) -> (usize, usize) {
        (self.cursor, self.order.entries())
    }

    /// The queued chunk sent next, if any. Walks the skipped entries after the head.
    pub fn next_queued(&self) -> Option<ChunkPos> {
        let centre = self.centre?;
        (self.cursor..self.order.entries()).find_map(|i| match self.step(centre, i) {
            Step::Queued(pos) => Some(pos),
            Step::End | Step::Skip => None,
        })
    }

    pub fn in_flight_len(&self) -> usize {
        self.in_flight.len()
    }

    /// Chunks in flight at most.
    pub fn window(&self) -> usize {
        self.window
    }

    /// Whether the client has `pos` or is receiving it (in flight or sent): what it must be
    /// told about changes of `pos` (a queued chunk goes out at its latest revision anyway).
    /// Any position, in constant time: outside the retained cylinder nothing is held, inside it
    /// the bits tell every position apart. Asked for each change of a tick and each client.
    pub fn holds(&self, pos: ChunkPos) -> bool {
        self.centre
            .is_some_and(|centre| self.interest.retained().contains(centre, pos))
            && self.held.contains(pos)
    }

    /// The chunks the client has or is receiving.
    pub fn held(&self) -> impl Iterator<Item = ChunkPos> + '_ {
        self.chunks.keys().copied()
    }

    /// Moves the player to `centre` (its chunk). Call it on every chunk change; same centre
    /// is a no-op.
    ///
    /// Returns the chunks to unload (`ChunkUnload`), sorted: those the client has or is
    /// receiving, outside [`Interest::retained`]. Queued chunks outside the new cylinder are
    /// dropped silently (the walk around the new centre no longer meets them), and the queue
    /// restarts from the nearest chunk (a teleport replaces it instead of growing it).
    pub fn set_centre(&mut self, centre: ChunkPos) -> Vec<ChunkPos> {
        if self.centre == Some(centre) {
            return Vec::new();
        }
        let unload = match self.centre {
            Some(old) if is_adjacent(old, centre) => self.unload_ring(old, centre),
            _ => self.unload_outside(centre),
        };
        self.centre = Some(centre);
        self.restart_queue();
        unload
    }

    /// Replaces the cylinder (a view distance change, ADR 0014 amendment of 2026-12-10) and
    /// recomputes around the current centre exactly as a centre change does: returns the
    /// chunks to unload (sorted: those the client has or is receiving, outside the **new**
    /// [`Interest::retained`]), drops the queued chunks outside it and restarts the queue, so
    /// a smaller cylinder sends nothing more and a larger one queues only what is missing.
    /// Same interest, or no centre yet (the first [`Self::set_centre`] uses it): nothing to
    /// unload. The window and what is in flight are untouched. The order goes back to nearest
    /// first (always available, built at start-up): the next [`Self::set_heading`] brings the
    /// heading's sector back when `ViewTables` may build or has its table.
    pub fn set_interest(&mut self, interest: Interest) -> Vec<ChunkPos> {
        if interest == self.interest {
            return Vec::new();
        }
        self.interest = interest;
        self.view = View::NONE;
        self.order = Order::plain(interest);
        let unload = match self.centre {
            Some(centre) => self.unload_outside(centre),
            None => Vec::new(),
        };
        // Every held chunk is now inside the new retained cylinder: the new box holds them.
        self.held = HeldBits::new(interest);
        for &pos in self.chunks.keys() {
            self.held.insert(pos);
        }
        self.restart_queue();
        unload
    }

    /// The queue starts over from the nearest chunk: after a centre or cylinder change.
    fn restart_queue(&mut self) {
        self.cursor = 0;
        self.generated_up_to = 0;
        self.missing.clear();
    }

    /// Forgets and returns (sorted) every held chunk outside the retained cylinder around
    /// `centre`: one pass over the held chunks (a teleport, a new cylinder).
    fn unload_outside(&mut self, centre: ChunkPos) -> Vec<ChunkPos> {
        let retained = self.interest.retained();
        let mut unload = Vec::new();
        self.chunks.retain(|&pos, _| {
            let keep = retained.contains(centre, pos);
            if !keep {
                unload.push(pos);
            }
            keep
        });
        for &pos in &unload {
            self.held.remove(pos);
        }
        // `BTreeMap::retain` visits the keys in order: already sorted.
        unload
    }

    /// [`Self::unload_outside`] for a move from `old` to an adjacent chunk `new`. Every held
    /// chunk is inside the retained cylinder around `old`, so those to unload are in the part
    /// of it outside the retained cylinder around `new`: only that part is looked at (the
    /// columns that leave the disc, all their layers; for a vertical move, the layer every
    /// other column leaves), with a bit test per position.
    fn unload_ring(&mut self, old: ChunkPos, new: ChunkPos) -> Vec<ChunkPos> {
        let retained = self.interest.retained();
        let (r, h, below) = (retained.radius(), retained.half_height(), retained.below());
        let r2 = i64::from(r) * i64::from(r);
        let mut unload = Vec::new();
        for dz in -r..=r {
            let width = (r2 - i64::from(dz) * i64::from(dz)).isqrt();
            let width = i32::try_from(width).unwrap_or(r);
            for dx in -width..=width {
                let (Some(x), Some(z)) = (old.x.checked_add(dx), old.z.checked_add(dz)) else {
                    continue;
                };
                let [ndx, _, ndz] = offset(new, ChunkPos::new(x, new.y, z));
                let column_kept = ndx * ndx + ndz * ndz <= r2;
                if column_kept && old.y == new.y {
                    continue;
                }
                for dy in -(h + below)..=h {
                    let Some(y) = old.y.checked_add(dy) else {
                        continue;
                    };
                    let pos = ChunkPos::new(x, y, z);
                    let [_, ndy, _] = offset(new, pos);
                    if column_kept && retained.holds_layer(ndy) {
                        continue;
                    }
                    // In the retained box around `old`, where a bit belongs to one position
                    // only: the bit is the map's answer, without the lookup.
                    if pos.is_in_world() && self.held.contains(pos) {
                        self.chunks.remove(&pos);
                        self.held.remove(pos);
                        unload.push(pos);
                    }
                }
            }
        }
        unload.sort_unstable();
        unload
    }

    /// What entry `i` of the order is around `centre`. Every position of the order is in the
    /// cylinder, so in the retained box the bits tell apart.
    fn step(&self, centre: ChunkPos, i: usize) -> Step {
        match self.order.at(centre, i) {
            None => Step::End,
            Some(Some(pos))
                if pos.is_in_world()
                    && !self.held.contains(pos)
                    && !self.missing.contains(&pos) =>
            {
                Step::Queued(pos)
            }
            Some(_) => Step::Skip,
        }
    }

    /// Takes up to `max` queued chunks, nearest first, without exceeding the window, and marks
    /// them in flight at their revision. The caller sends one `ChunkData` per entry, in order.
    /// [`Self::take_one`] repeated: see there.
    pub fn take_next(
        &mut self,
        max: usize,
        mut availability: impl FnMut(ChunkPos) -> Availability,
    ) -> Vec<(ChunkPos, ChunkRevision)> {
        let mut sent = Vec::new();
        while sent.len() < max {
            let Some(chunk) = self.take_one(&mut availability) else {
                break;
            };
            sent.push(chunk);
        }
        sent
    }

    /// Takes the next queued chunk unless the window is full, and marks it in flight at its
    /// revision: the caller sends its `ChunkData`. No allocation.
    ///
    /// Strictly nearest first: it stops at the first [`Availability::Pending`] chunk, which
    /// stays queued (generation is prioritised by distance, so the head of the queue is
    /// generated next). A [`Availability::Missing`] chunk is dropped from the queue and
    /// forgotten, so the next centre change queues it again. Each call asks `availability`
    /// about the chunk it sends, the missing ones and one pending at most; the entries it
    /// skips (held, outside the world) cost a bit test each, and the head only moves forward:
    /// the whole order once per centre at most. A full window walks nothing.
    pub fn take_one(
        &mut self,
        mut availability: impl FnMut(ChunkPos) -> Availability,
    ) -> Option<(ChunkPos, ChunkRevision)> {
        if self.in_flight.len() >= self.window {
            return None;
        }
        let centre = self.centre?;
        loop {
            match self.step(centre, self.cursor) {
                Step::End => return None,
                Step::Skip => {}
                Step::Queued(pos) => match availability(pos) {
                    Availability::Pending => return None,
                    Availability::Ready(rev) => {
                        self.chunks.insert(pos, ChunkState::InFlight(rev));
                        self.held.insert(pos);
                        self.in_flight.push_back(pos);
                        *self.in_flight_sends.entry(pos).or_insert(0) += 1;
                        self.cursor += 1;
                        return Some((pos, rev));
                    }
                    Availability::Missing => {
                        self.missing.insert(pos);
                    }
                },
            }
            self.cursor += 1;
        }
    }

    /// A tick's walk over the chunks to generate for this client
    /// ([`Self::next_to_generate`]), which asks about `scan` queued entries at most.
    pub fn generation_scan(&self, scan: usize) -> GenerationScan {
        GenerationScan {
            next: self.generated_up_to.max(self.cursor),
            left: scan,
        }
    }

    /// The next queued chunk the server should generate for this client, nearest first, among
    /// those `handled` says are neither generated nor being generated. Asked for one at a time:
    /// with many clients, only a few of each one's chunks are among the nearest of all. Each
    /// scan resumes after the queue's prefix already handled (a handled chunk stays so while it
    /// is queued: it is in the interest, so never unloaded, and a generation task always ends
    /// loaded or failed (a load that failed is tried again without being asked for); one whose
    /// last save is awaited is asked for again ([`Self::ask_again`]); a task is
    /// cancelled only outside every stream's retained cylinder, so never while queued).
    /// Bounded work: the entries skipped (held, outside the world) cost a bit test each, and
    /// the whole order is scanned once per centre at most.
    pub fn next_to_generate(
        &mut self,
        scan: &mut GenerationScan,
        mut handled: impl FnMut(ChunkPos) -> bool,
    ) -> Option<ChunkPos> {
        let centre = self.centre?;
        while scan.left > 0 {
            let place = scan.next;
            match self.step(centre, place) {
                Step::End => return None,
                Step::Skip => {}
                Step::Queued(pos) => {
                    scan.left -= 1;
                    if !handled(pos) {
                        scan.next = place + 1;
                        return Some(pos);
                    }
                }
            }
            if place <= self.generated_up_to.max(self.cursor) {
                self.generated_up_to = place + 1;
            }
            scan.next = place + 1;
        }
        None
    }

    /// The other queued chunks of `pos`'s chunk column that `handled` rejects, first in this
    /// client's order first: generated right after `pos`, they find what the generator worked
    /// out for the whole column. At most a cylinder's layers.
    pub fn column_to_generate(
        &self,
        pos: ChunkPos,
        mut handled: impl FnMut(ChunkPos) -> bool,
    ) -> Vec<ChunkPos> {
        let Some(centre) = self.centre else {
            return Vec::new();
        };
        let (up, down) = (
            self.interest.half_height(),
            self.interest.half_height() + self.interest.below(),
        );
        let mut layers: Vec<ChunkPos> = (centre.y.saturating_sub(down)
            ..=centre.y.saturating_add(up))
            .map(|y| ChunkPos::new(pos.x, y, pos.z))
            .filter(|&at| {
                at != pos
                    && self.interest.contains(centre, at)
                    && !self.held.contains(at)
                    && !self.missing.contains(&at)
                    && !handled(at)
            })
            .collect();
        layers.sort_by_key(|&at| (self.rank(at), at));
        layers
    }

    /// The server has `pos` at last: if this client's queue dropped it
    /// ([`Availability::Missing`]), it is queued again, and the queue restarts from the nearest
    /// chunk, as after a heading change (a bit test per held entry).
    pub fn queue_again(&mut self, pos: ChunkPos) {
        if self.missing.remove(&pos) {
            self.cursor = 0;
            self.generated_up_to = 0;
        }
    }

    /// `pos` can be loaded from now on: if this client waits for it, the walk over the chunks to
    /// generate, which may have passed it, starts over.
    pub fn ask_again(&mut self, pos: ChunkPos) {
        if self.state(pos) == Some(ChunkState::Queued) {
            self.generated_up_to = 0;
        }
    }

    /// Frees window slots for `count` acknowledged chunks (oldest first). Returns the excess:
    /// how much of `count` exceeded the chunks in flight (ignored; the caller counts it).
    pub fn ack(&mut self, count: u16) -> u16 {
        let acked = usize::from(count).min(self.in_flight.len());
        for _ in 0..acked {
            let Some(pos) = self.in_flight.pop_front() else {
                break;
            };
            // Unloaded then sent again: the later send is still in flight.
            match self.in_flight_sends.get_mut(&pos) {
                Some(sends) if *sends > 1 => {
                    *sends -= 1;
                    continue;
                }
                _ => {
                    self.in_flight_sends.remove(&pos);
                }
            }
            if let Some(state) = self.chunks.get_mut(&pos)
                && let ChunkState::InFlight(rev) = *state
            {
                *state = ChunkState::Sent(rev);
            }
        }
        // `acked <= count`, so the difference fits.
        count.saturating_sub(u16::try_from(acked).unwrap_or(u16::MAX))
    }
}

/// Whether `a` and `b` are the same chunk or neighbours (faces, edges, corners).
fn is_adjacent(a: ChunkPos, b: ChunkPos) -> bool {
    offset(a, b).iter().all(|d| d.abs() <= 1)
}

/// The held chunks as one bit per cell of a box the size of the retained cylinder's bounding
/// box, indexed by position modulo its sides. Every held chunk is inside the retained cylinder
/// around the centre (`set_centre` and `set_interest` unload the others), so two held chunks
/// never share a bit, and for a position inside that box the bit says exactly whether it is
/// held. Outside the box a bit can belong to another chunk: [`ClientChunks::holds`] rules those
/// positions out first. About 31 KB at the code ceilings (layers below included).
#[derive(Clone)]
struct HeldBits {
    side: i32,
    layers: i32,
    words: Vec<u64>,
}

impl HeldBits {
    fn new(interest: Interest) -> Self {
        let retained = interest.retained();
        let side = 2 * retained.radius() + 1;
        let layers = 2 * retained.half_height() + 1 + retained.below();
        let bits = usize::try_from(side * side * layers).unwrap_or(0);
        Self {
            side,
            layers,
            words: vec![0; bits.div_ceil(64)],
        }
    }

    /// The word and the bit of `pos`.
    fn slot(&self, pos: ChunkPos) -> (usize, u64) {
        let x = pos.x.rem_euclid(self.side);
        let z = pos.z.rem_euclid(self.side);
        let y = pos.y.rem_euclid(self.layers);
        // Non-negative and below `side² × layers`: the conversion never fails.
        let index = usize::try_from((y * self.side + z) * self.side + x).unwrap_or(0);
        (index / 64, 1 << (index % 64))
    }

    fn contains(&self, pos: ChunkPos) -> bool {
        let (word, bit) = self.slot(pos);
        self.words.get(word).is_some_and(|w| w & bit != 0)
    }

    fn insert(&mut self, pos: ChunkPos) {
        let (word, bit) = self.slot(pos);
        if let Some(w) = self.words.get_mut(word) {
            *w |= bit;
        }
    }

    fn remove(&mut self, pos: ChunkPos) {
        let (word, bit) = self.slot(pos);
        if let Some(w) = self.words.get_mut(word) {
            *w &= !bit;
        }
    }
}

impl fmt::Debug for HeldBits {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let set: u32 = self.words.iter().map(|w| w.count_ones()).sum();
        write!(
            f,
            "HeldBits({}×{}×{}, {set} set)",
            self.side, self.layers, self.side
        )
    }
}
#[cfg(test)]
mod tests;
