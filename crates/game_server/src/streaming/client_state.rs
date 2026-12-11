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
    /// The server will never have it (generation failed): forget it until the next centre
    /// change.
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
/// client holds (in flight or sent) and those the server will never have. A centre change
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
    /// being generated ([`Self::to_generate`]): its scan resumes here.
    generated_up_to: usize,
    /// Queued chunks the server will never have ([`Availability::Missing`]), forgotten until
    /// the next centre change.
    missing: BTreeSet<ChunkPos>,
    /// Sent and not acknowledged, in send order: the channel is ordered, so a cumulative
    /// `ChunkAck { count }` acknowledges the `count` oldest.
    in_flight: VecDeque<ChunkPos>,
    /// How many times each position is in `in_flight`: more than once for a chunk unloaded
    /// while in flight and sent again. An ack asks it whether a later send of the chunk is
    /// still in flight, instead of searching the window. At most a window of entries.
    in_flight_sends: BTreeMap<ChunkPos, usize>,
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
    /// Any position: asks the map, not the bits (which tell apart only positions near the
    /// centre).
    pub fn holds(&self, pos: ChunkPos) -> bool {
        self.chunks.contains_key(&pos)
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
        let (r, h) = (retained.radius(), retained.half_height());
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
                for dy in -h..=h {
                    let Some(y) = old.y.checked_add(dy) else {
                        continue;
                    };
                    let pos = ChunkPos::new(x, y, z);
                    let [_, ndy, _] = offset(new, pos);
                    if column_kept && ndy.abs() <= i64::from(h) {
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

    /// The queued chunks the server should generate next for this client: up to `max` of
    /// them, nearest first, among those `handled` says are neither generated nor being
    /// generated. Asks `handled` about `scan` queued entries at most, resuming after the
    /// queue's prefix already handled (a handled chunk stays so while it is queued: it is in
    /// the interest, so never unloaded, and a generation task always ends loaded or failed; it
    /// is cancelled only outside every stream's retained cylinder, so never while queued).
    /// Bounded work: the entries skipped (held, outside the world) cost a bit test each, and
    /// the whole order is scanned once per centre at most.
    pub fn to_generate(
        &mut self,
        max: usize,
        scan: usize,
        mut handled: impl FnMut(ChunkPos) -> bool,
    ) -> Vec<ChunkPos> {
        let mut found = Vec::new();
        let Some(centre) = self.centre else {
            return found;
        };
        let mut looked = 0;
        let mut i = self.generated_up_to.max(self.cursor);
        while found.len() < max && looked < scan {
            match self.step(centre, i) {
                Step::End => break,
                Step::Skip => {
                    if found.is_empty() {
                        self.generated_up_to = i + 1;
                    }
                }
                Step::Queued(pos) => {
                    looked += 1;
                    if !handled(pos) {
                        found.push(pos);
                    } else if found.is_empty() {
                        self.generated_up_to = i + 1;
                    }
                }
            }
            i += 1;
        }
        found
    }

    /// Makes [`ClientChunks::to_generate`] look again from the queue's head: a chunk it
    /// passed as handled may need a new acquire (its load failed and its back-off ran out).
    /// Bounded: the next scans cost at most `scan` entries per tick, as after a centre change.
    pub fn rescan_generation(&mut self) {
        self.generated_up_to = self.cursor;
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
/// held. Outside the box a bit can belong to another chunk: ask the map there
/// ([`ClientChunks::holds`]). About 22 KB at the code ceilings.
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
        let layers = 2 * retained.half_height() + 1;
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
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::collections::BTreeSet;

    const REV: ChunkRevision = ChunkRevision(7);

    fn small() -> Interest {
        Interest::new(3, 2).unwrap()
    }

    /// Sends and acknowledges everything queued. Returns how many chunks were sent.
    fn drain(client: &mut ClientChunks) -> usize {
        let mut total = 0;
        loop {
            let sent = client
                .take_next(usize::MAX, |_| Availability::Ready(REV))
                .len();
            if sent == 0 {
                return total;
            }
            total += sent;
            assert_eq!(client.ack(u16::try_from(sent).unwrap()), 0);
        }
    }

    #[test]
    fn states_follow_send_and_ack() {
        let mut client = ClientChunks::new(small(), 2);
        let origin = ChunkPos::new(0, 0, 0);
        assert!(client.set_centre(origin).is_empty());
        assert_eq!(client.state(origin), Some(ChunkState::Queued));

        let sent = client.take_next(10, |_| Availability::Ready(REV));
        assert_eq!(sent.len(), 2, "window of 2");
        assert_eq!(sent.first(), Some(&(origin, REV)), "nearest first");
        assert_eq!(client.state(origin), Some(ChunkState::InFlight(REV)));
        assert!(
            client
                .take_next(10, |_| Availability::Ready(REV))
                .is_empty(),
            "window full"
        );

        assert_eq!(client.ack(5), 3, "excess");
        assert_eq!(client.state(origin), Some(ChunkState::Sent(REV)));
        assert_eq!(client.in_flight_len(), 0);
    }

    #[test]
    fn missing_chunks_are_skipped_without_using_the_window() {
        let mut client = ClientChunks::new(small(), 3);
        let origin = ChunkPos::new(0, 0, 0);
        client.set_centre(origin);
        let queued = client.queued_len();
        // Chunks with x < 0 failed to generate.
        let exists = |pos: ChunkPos| {
            if pos.x >= 0 {
                Availability::Ready(REV)
            } else {
                Availability::Missing
            }
        };
        let sent = client.take_next(10, exists);
        assert_eq!(sent.len(), 3, "the window is filled with existing chunks");
        assert!(sent.iter().all(|(pos, _)| pos.x >= 0));
        let missing = ChunkPos::new(-1, 0, 0);
        assert_eq!(client.state(missing), None, "forgotten");
        assert!(!client.holds(missing));
        assert!(client.holds(origin));
        client.ack(3);
        let mut total = 3;
        loop {
            let sent = client.take_next(usize::MAX, exists).len();
            if sent == 0 {
                break;
            }
            total += sent;
            client.ack(u16::try_from(sent).unwrap());
        }
        assert_eq!(client.queued_len(), 0);
        assert!(total < queued, "missing chunks were not sent");
        // A centre change queues the missing chunk again.
        client.set_centre(ChunkPos::new(1, 0, 0));
        client.set_centre(origin);
        assert_eq!(client.state(missing), Some(ChunkState::Queued));
    }

    /// A chunk not generated yet blocks the queue (nearest first, strictly) without being
    /// dropped, and goes out once ready.
    #[test]
    fn a_pending_chunk_stays_queued_and_goes_out_when_ready() {
        let mut client = ClientChunks::new(small(), 8);
        let origin = ChunkPos::new(0, 0, 0);
        client.set_centre(origin);
        let queued = client.queued_len();
        let order = small().wanted(origin);
        let third = order[2];
        let ready_but = |pending: Option<ChunkPos>| {
            move |pos: ChunkPos| {
                if Some(pos) == pending {
                    Availability::Pending
                } else {
                    Availability::Ready(REV)
                }
            }
        };
        let sent = client.take_next(usize::MAX, ready_but(Some(third)));
        assert_eq!(
            sent.iter().map(|&(p, _)| p).collect::<Vec<_>>(),
            order[..2],
            "stops before the pending chunk"
        );
        assert_eq!(client.state(third), Some(ChunkState::Queued));
        assert_eq!(client.queued_len(), queued - 2);
        assert!(
            client
                .take_next(usize::MAX, ready_but(Some(third)))
                .is_empty()
        );
        // Generated: it goes out first.
        let sent = client.take_next(usize::MAX, ready_but(None));
        assert_eq!(sent.first().map(|&(p, _)| p), Some(third));
    }

    /// A chunk passed as handled (its acquire was in progress) that needs a new acquire (its
    /// load failed) is found again only after `rescan_generation`.
    #[test]
    fn rescan_generation_finds_a_chunk_passed_as_handled() {
        let mut client = ClientChunks::new(small(), 4);
        let origin = ChunkPos::new(0, 0, 0);
        client.set_centre(origin);
        let order = small().wanted(origin);
        // The first three are being acquired: handled, the cursor passes them.
        let mut handled: BTreeSet<ChunkPos> = order[..3].iter().copied().collect();
        assert_eq!(
            client.to_generate(1, 100, |p| handled.contains(&p)),
            order[3..4]
        );
        // The second one's load failed and its back-off ran out: not handled any more.
        handled.remove(&order[1]);
        handled.insert(order[3]);
        assert_eq!(
            client.to_generate(1, 100, |p| handled.contains(&p)),
            order[4..5],
            "the cursor is past it"
        );
        client.rescan_generation();
        assert_eq!(
            client.to_generate(1, 100, |p| handled.contains(&p)),
            order[1..2]
        );
    }

    #[test]
    fn to_generate_is_nearest_first_bounded_and_resumes_after_the_handled_prefix() {
        let mut client = ClientChunks::new(small(), 4);
        let origin = ChunkPos::new(0, 0, 0);
        client.set_centre(origin);
        let order = small().wanted(origin);
        let mut generated: BTreeSet<ChunkPos> = BTreeSet::new();
        let mut looked = 0;
        // Nothing generated: the nearest `max`.
        let first = client.to_generate(3, 100, |p| {
            looked += 1;
            generated.contains(&p)
        });
        assert_eq!(first, order[..3]);
        assert_eq!(looked, 3, "stops once `max` are found");
        // The first five are generated: the scan skips them once, then resumes after them.
        generated.extend(order[..5].iter().copied());
        assert_eq!(
            client.to_generate(2, 100, |p| generated.contains(&p)),
            order[5..7]
        );
        let mut looked = 0;
        let next = client.to_generate(1, 100, |p| {
            looked += 1;
            generated.contains(&p)
        });
        assert_eq!(next, order[5..6]);
        assert_eq!(looked, 1, "the handled prefix is not scanned again");
        // `scan` bounds the entries looked at, whatever is found.
        generated.extend(order[5..20].iter().copied());
        let mut looked = 0;
        assert!(
            client
                .to_generate(5, 4, |p| {
                    looked += 1;
                    generated.contains(&p)
                })
                .is_empty()
        );
        assert_eq!(looked, 4);
        // Sending from the head keeps the cursor on the same chunks.
        let sent = client.take_next(2, |_| Availability::Ready(REV)).len();
        assert_eq!(sent, 2);
        let found = client.to_generate(1, usize::MAX, |p| generated.contains(&p));
        assert_eq!(found, order[20..21]);
        // A new centre rebuilds the queue: the scan starts over.
        client.set_centre(ChunkPos::new(50, 0, 0));
        let far = small().wanted(ChunkPos::new(50, 0, 0));
        assert_eq!(client.to_generate(1, 1, |_| false), far[..1]);
    }

    /// Shrinking unloads what leaves the new retained cylinder and drops the queued chunks
    /// outside the new cylinder; growing queues only the missing chunks, nearest first.
    #[test]
    fn a_new_interest_unloads_or_queues_around_the_same_centre() {
        let (large, small) = (Interest::new(6, 2).unwrap(), Interest::new(2, 1).unwrap());
        let origin = ChunkPos::new(0, 0, 0);
        let mut client = ClientChunks::new(large, 8);
        // No centre yet: only remembered.
        assert!(client.set_interest(small).is_empty());
        assert_eq!(client.interest(), small);
        assert_eq!(client.queued_len(), 0);
        client.set_interest(large);
        client.set_centre(origin);
        drain(&mut client);
        let held: BTreeSet<_> = large.wanted(origin).into_iter().collect();
        assert!(held.iter().all(|&p| client.holds(p)));

        let unload = client.set_interest(small);
        let expected: Vec<_> = held
            .iter()
            .copied()
            .filter(|&p| !small.retained().contains(origin, p))
            .collect();
        assert!(!expected.is_empty());
        assert_eq!(
            unload, expected,
            "sorted, outside the new retained cylinder"
        );
        assert!(unload.iter().all(|&p| client.state(p).is_none()));
        assert_eq!(client.queued_len(), 0, "everything kept was already sent");
        assert!(
            client.set_interest(small).is_empty(),
            "same interest: no-op"
        );

        // Growing back: the unloaded chunks are queued again, nearest first, nothing else.
        assert!(client.set_interest(large).is_empty());
        let queued: Vec<_> = large
            .wanted(origin)
            .into_iter()
            .filter(|p| unload.contains(p))
            .collect();
        assert_eq!(client.queued_len(), queued.len());
        assert_eq!(client.next_queued(), queued.first().copied());
        assert_eq!(drain(&mut client), queued.len());
    }

    /// A queued chunk outside a smaller cylinder is dropped silently (never sent, nothing
    /// to unload), and chunks in flight stay in flight until acknowledged.
    #[test]
    fn shrinking_drops_the_queue_outside_and_keeps_the_window() {
        let (large, small) = (Interest::new(6, 2).unwrap(), Interest::new(2, 1).unwrap());
        let origin = ChunkPos::new(0, 0, 0);
        let mut client = ClientChunks::new(large, 4);
        client.set_centre(origin);
        let sent = client.take_next(usize::MAX, |_| Availability::Ready(REV));
        assert_eq!(sent.len(), 4);
        let unload = client.set_interest(small);
        assert!(
            unload.is_empty(),
            "the 4 nearest are inside the small cylinder"
        );
        assert_eq!(client.in_flight_len(), 4);
        let remaining = small.wanted(origin).len() - 4;
        assert_eq!(client.queued_len(), remaining);
        assert_eq!(client.ack(4), 0);
        assert_eq!(drain(&mut client), remaining);
    }

    #[test]
    fn same_centre_is_a_no_op() {
        let mut client = ClientChunks::new(small(), 4);
        client.set_centre(ChunkPos::new(0, 0, 0));
        client.take_next(4, |_| Availability::Ready(REV));
        let queued = client.queued_len();
        assert!(client.set_centre(ChunkPos::new(0, 0, 0)).is_empty());
        assert_eq!(client.queued_len(), queued);
    }

    #[test]
    fn teleport_replaces_the_queue() {
        let interest = small();
        let mut client = ClientChunks::new(interest, 4);
        let (a, b) = (ChunkPos::new(0, 0, 0), ChunkPos::new(500, 0, -500));
        client.set_centre(a);
        let sent: Vec<_> = client
            .take_next(4, |_| Availability::Ready(REV))
            .into_iter()
            .map(|(p, _)| p)
            .collect();
        client.ack(2);

        let unload = client.set_centre(b);
        // Every chunk the client has or is receiving is unloaded; queued ones just vanish.
        assert_eq!(unload, {
            let mut s = sent.clone();
            s.sort();
            s
        });
        let wanted = interest.wanted(b);
        assert_eq!(client.queued_len(), wanted.len());
        assert_eq!(
            client
                .take_next(usize::MAX, |_| Availability::Ready(REV))
                .len(),
            2,
            "2 slots still taken"
        );
        for pos in &sent {
            assert_eq!(client.state(*pos), None);
        }
    }

    #[test]
    fn resent_after_unload_stays_in_flight_until_its_own_ack() {
        let mut client = ClientChunks::new(small(), 8);
        let (a, far) = (ChunkPos::new(0, 0, 0), ChunkPos::new(100, 0, 0));
        client.set_centre(a);
        client.take_next(1, |_| Availability::Ready(REV)); // `a` in flight
        client.set_centre(far); // unloaded while in flight
        client.set_centre(a); // queued again
        client.take_next(1, |_| Availability::Ready(ChunkRevision(8)));
        assert_eq!(client.in_flight_len(), 2);
        client.ack(1);
        assert_eq!(
            client.state(a),
            Some(ChunkState::InFlight(ChunkRevision(8)))
        );
        client.ack(1);
        assert_eq!(client.state(a), Some(ChunkState::Sent(ChunkRevision(8))));
    }

    fn any_centre() -> impl Strategy<Value = ChunkPos> {
        let axis = prop_oneof![-40..40, 1015..1030, -1030..-1015];
        (axis.clone(), -18..18, axis).prop_map(|(x, y, z)| ChunkPos::new(x, y, z))
    }

    #[derive(Clone, Debug)]
    enum Op {
        Move(ChunkPos),
        Take(usize),
        Ack(u16),
    }

    fn any_op() -> impl Strategy<Value = Op> {
        prop_oneof![
            any_centre().prop_map(Op::Move),
            (0usize..50).prop_map(Op::Take),
            (0u16..60).prop_map(Op::Ack),
        ]
    }

    proptest! {
        #[test]
        fn window_and_bounds_hold(window in 1usize..40, ops in proptest::collection::vec(any_op(), 1..40)) {
            let interest = small();
            let mut client = ClientChunks::new(interest, window);
            for op in ops {
                match op {
                    Op::Move(centre) => {
                        for pos in client.set_centre(centre) {
                            prop_assert!(!interest.retained().contains(centre, pos));
                        }
                        prop_assert!(client.queued_len() <= interest.wanted(centre).len());
                    }
                    Op::Take(max) => {
                        let before = client.in_flight_len();
                        let sent = client.take_next(max, |_| Availability::Ready(REV));
                        prop_assert!(sent.len() <= max);
                        for (pos, _) in &sent {
                            prop_assert!(pos.is_in_world());
                        }
                        prop_assert_eq!(client.in_flight_len(), before + sent.len());
                    }
                    Op::Ack(count) => {
                        let before = client.in_flight_len();
                        let excess = client.ack(count);
                        let acked = usize::from(count - excess);
                        prop_assert_eq!(acked, before.min(usize::from(count)));
                        prop_assert_eq!(client.in_flight_len(), before - acked);
                    }
                }
                prop_assert!(client.in_flight_len() <= window);
            }
        }

        #[test]
        fn walking_along_a_border_does_not_thrash(
            centre in any_centre(),
            step in (-1..=1, -1..=1, -1..=1),
            trips in 2usize..6,
        ) {
            let next = ChunkPos::new(centre.x + step.0, centre.y + step.1, centre.z + step.2);
            let mut client = ClientChunks::new(small(), 16);
            client.set_centre(centre);
            drain(&mut client);
            client.set_centre(next);
            drain(&mut client);
            // Both cylinders are now loaded: going back and forth unloads and resends nothing.
            for _ in 0..trips {
                for pos in [centre, next] {
                    prop_assert!(client.set_centre(pos).is_empty());
                    prop_assert_eq!(drain(&mut client), 0);
                }
            }
        }

        #[test]
        fn queue_is_the_missing_part_of_the_cylinder(
            first in any_centre(),
            second in any_centre(),
            take in 0usize..100,
        ) {
            let interest = small();
            let mut client = ClientChunks::new(interest, 64);
            client.set_centre(first);
            client.take_next(take, |_| Availability::Ready(REV));
            client.set_centre(second);
            let queued: BTreeSet<_> = interest
                .wanted(second)
                .into_iter()
                .filter(|&p| client.state(p) == Some(ChunkState::Queued))
                .collect();
            prop_assert_eq!(queued.len(), client.queued_len());
            // Same nearest-first order as `wanted`, deterministic.
            let order: Vec<_> = client.take_next(usize::MAX, |_| Availability::Ready(REV)).into_iter().map(|(p, _)| p).collect();
            let expected: Vec<_> = interest.wanted(second).into_iter().filter(|p| queued.contains(p)).take(order.len()).collect();
            prop_assert_eq!(order, expected);
        }

        /// A walk of one-chunk moves (faces, edges, corners, vertical too) with some teleports:
        /// the ring-only unload of an adjacent move returns exactly what a sweep of every held
        /// chunk would, and the bits always mirror the map.
        #[test]
        fn adjacent_moves_unload_what_a_full_sweep_would(
            start in any_centre(),
            moves in proptest::collection::vec(
                prop_oneof![
                    4 => (-1..=1, -1..=1, -1..=1).prop_map(|(x, y, z)| (x, y, z, false)),
                    1 => (-30..30, -3..3, -30..30).prop_map(|(x, y, z)| (x, y, z, true)),
                ],
                1..12,
            ),
            sent_per_stop in 0usize..400,
        ) {
            let mut client = ClientChunks::new(Interest::new(4, 2).unwrap(), 512);
            client.set_centre(start);
            let mut centre = start;
            for (x, y, z, _) in moves {
                // Hold part of the cylinder, some of it in flight.
                let sent = client.take_next(sent_per_stop, |_| Availability::Ready(REV)).len();
                client.ack(u16::try_from(sent / 2).unwrap());
                let next = ChunkPos::new(centre.x + x, centre.y + y, centre.z + z);
                let expected = client.clone().unload_outside(next);
                prop_assert_eq!(client.set_centre(next), expected);
                centre = next;
                let mut bits = 0;
                for &pos in client.chunks.keys() {
                    prop_assert!(client.held.contains(pos), "{pos:?}");
                    bits += 1;
                }
                let set: u32 = client.held.words.iter().map(|w| w.count_ones()).sum();
                prop_assert_eq!(usize::try_from(set).unwrap(), bits);
            }
        }
    }

    /// A chunk crossing restarts the queue without sorting anything, and the walk to the new
    /// chunks skips the held ones: after a full fill at radius 12, one step sends exactly the
    /// new ring, nearest first, as a full rebuild would order it.
    #[test]
    fn a_crossing_sends_the_new_ring_in_the_full_order() {
        let interest = Interest::new(12, 2).unwrap();
        let mut client = ClientChunks::new(interest, MAX_WINDOW);
        let origin = ChunkPos::new(0, 0, 0);
        client.set_centre(origin);
        drain(&mut client);
        let next = ChunkPos::new(1, 0, 0);
        let unload = client.set_centre(next);
        assert!(
            unload.is_empty(),
            "the retained cylinder keeps one more ring"
        );
        let old: BTreeSet<_> = interest.wanted(origin).into_iter().collect();
        let ring: Vec<_> = interest
            .wanted(next)
            .into_iter()
            .filter(|p| !old.contains(p))
            .collect();
        assert!(!ring.is_empty());
        assert_eq!(client.next_queued(), ring.first().copied());
        let mut sent = Vec::new();
        loop {
            let batch = client.take_next(usize::MAX, |_| Availability::Ready(REV));
            if batch.is_empty() {
                break;
            }
            client.ack(u16::try_from(batch.len()).unwrap());
            sent.extend(batch.into_iter().map(|(p, _)| p));
        }
        assert_eq!(sent, ring);
        let (cursor, entries) = client.queue_cursor();
        assert_eq!(cursor, entries, "the whole order walked once");
    }

    /// Yaw of the centre of heading sector `sector` (16 sectors per turn).
    fn yaw(sector: u16) -> u16 {
        sector * 4096
    }

    /// Sends everything queued, acknowledging as it goes; returns the positions in send order.
    fn drain_order(client: &mut ClientChunks) -> Vec<ChunkPos> {
        let mut sent = Vec::new();
        loop {
            let batch = client.take_next(usize::MAX, |_| Availability::Ready(REV));
            if batch.is_empty() {
                return sent;
            }
            client.ack(u16::try_from(batch.len()).unwrap());
            sent.extend(batch.into_iter().map(|(p, _)| p));
        }
    }

    /// Stage 6: the queue follows the heading's sector order, a turn reorders what is left
    /// without unloading or dropping anything (what is behind is still sent, later), and a
    /// heading wavering within the hysteresis changes nothing.
    #[test]
    fn turning_reorders_the_queue_and_drops_nothing() {
        let interest = Interest::new(6, 2).unwrap();
        let origin = ChunkPos::new(0, 0, 0);
        let mut tables = ViewTables::default();
        let mut client = ClientChunks::new(interest, 40).with_view_bonus(50);
        client.set_centre(origin);
        assert!(client.set_heading(yaw(0), &mut tables));
        assert_eq!(client.heading_sector(), Some(0));
        let north: Vec<_> = tables
            .get(interest, View::new(Some(0), 50))
            .unwrap()
            .around(origin)
            .collect();
        let first: Vec<_> = client
            .take_next(usize::MAX, |_| Availability::Ready(REV))
            .into_iter()
            .map(|(p, _)| p)
            .collect();
        assert_eq!(first, north[..40], "the sector's order");
        assert_ne!(first, interest.wanted(origin)[..40], "not nearest first");
        client.ack(40);
        let queued = client.queued_len();

        // Facing south: same queue, other order (a new tick: one build allowed).
        tables.begin_tick();
        assert!(client.set_heading(yaw(8), &mut tables));
        let wiggle = [yaw(8) + 3000, yaw(8) - 3000];
        for yaw in wiggle {
            assert!(
                !client.set_heading(yaw, &mut tables),
                "within the hysteresis"
            );
        }
        assert_eq!(client.queued_len(), queued, "nothing dropped");
        assert!(first.iter().all(|&p| client.holds(p)), "nothing unloaded");
        let south: Vec<_> = tables
            .get(interest, View::new(Some(8), 50))
            .unwrap()
            .around(origin)
            .filter(|p| !first.contains(p))
            .collect();
        assert_eq!(drain_order(&mut client), south, "behind chunks still sent");
        assert_eq!(client.queued_len(), 0);
    }

    /// Turning around twice sorts nothing the second time: every sector's table is shared,
    /// so a sector change only swaps a pointer and restarts the walk. A sector whose table
    /// may not be built this tick (budget spent) leaves the order as it is.
    #[test]
    fn turning_reuses_the_sector_tables() {
        let interest = Interest::new(5, 1).unwrap();
        let mut tables = ViewTables::default();
        let mut client = ClientChunks::new(interest, 8).with_view_bonus(30);
        client.set_centre(ChunkPos::new(0, 0, 0));
        let mut orders = Vec::new();
        for sector in 0..16 {
            tables.begin_tick();
            assert!(client.set_heading(yaw(sector), &mut tables));
            orders.push(client.order.clone());
            // The tick's build is spent: a sector not built yet waits for the next tick.
            if sector < 15 {
                assert!(!client.set_heading(yaw(sector + 1), &mut tables));
            }
            assert_eq!(client.heading_sector(), Some(u8::try_from(sector).unwrap()));
        }
        assert_eq!(tables.builds, 16);
        for sector in 0..16 {
            assert!(
                client.set_heading(yaw(sector), &mut tables),
                "no budget needed"
            );
            assert!(client.order.same_table(&orders[usize::from(sector)]));
        }
        assert_eq!(tables.builds, 16, "nothing built again");
    }

    /// Without a view bonus (the default of a bare `ClientChunks`), the heading is ignored:
    /// nearest first.
    #[test]
    fn no_bonus_no_heading() {
        let mut client = ClientChunks::new(small(), 8);
        client.set_centre(ChunkPos::new(0, 0, 0));
        assert!(!client.set_heading(yaw(8), &mut ViewTables::default()));
        assert_eq!(client.heading_sector(), None);
        assert_eq!(
            drain_order(&mut client),
            small().wanted(ChunkPos::new(0, 0, 0))
        );
    }

    /// A view distance change goes back to the nearest-first order (always available), and
    /// the heading's sector comes back with the next heading.
    #[test]
    fn a_new_cylinder_starts_nearest_first() {
        let mut tables = ViewTables::default();
        let mut client = ClientChunks::new(small(), 8).with_view_bonus(50);
        client.set_centre(ChunkPos::new(0, 0, 0));
        assert!(client.set_heading(yaw(4), &mut tables));
        let large = Interest::new(5, 2).unwrap();
        client.set_interest(large);
        assert_eq!(client.heading_sector(), None);
        assert!(client.order.same_table(&Order::plain(large)));
        tables.begin_tick();
        assert!(client.set_heading(yaw(4), &mut tables));
        assert_eq!(client.heading_sector(), Some(4));
    }
}
