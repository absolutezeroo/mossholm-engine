//! Which blocks count again, and when: each block of the loaded chunks that counts, found by the chunks its
//! box is in, those that have to look at this tick, and those that wait. In memory only: all of it is found
//! again when a chunk comes back.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound;
use std::sync::Arc;

use bevy::log::warn;
use game_content::blocks::Counted;
use game_protocol::PlayerId;
use game_voxel::{Aabb, BlockId, BlockPos, ChunkPos, LocalPos};

use super::{SenseRules, Sensor};
use crate::mechanisms::Mechanism;

/// The most boxes in one chunk: a player who walks there, or a stack that moves, is looked for in each. A
/// block past them counts nothing until it is written again or its chunk comes back.
pub(crate) const MAX_SENSED_PER_CHUNK: usize = 256;

/// Past this many cells of a chunk where stacks changed in one tick, every block whose box is in that chunk
/// counts again, instead of those whose box holds one of them.
const MOST_CELLS_LOOKED_FOR: usize = 64;

/// Why a block waits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Wait {
    /// What it counts became less: that shows if it lasts so long.
    Lower,
    /// Its change was put off.
    Retry,
}

/// Where a player was when last looked at.
#[derive(Debug)]
struct Stood {
    body: Aabb,
    /// The boxes they were in.
    boxes: BTreeSet<BlockPos>,
}

/// The blocks that count, and counters since the start. Ticks count from the server's start.
#[derive(Default, Debug)]
pub struct SenseUpdates {
    pub rules: Arc<SenseRules>,
    /// The state of each, by chunk. Never an empty entry.
    chunks: BTreeMap<ChunkPos, BTreeMap<LocalPos, BlockId>>,
    /// Those whose box is in each chunk, theirs or another. Never an empty entry.
    over: BTreeMap<ChunkPos, BTreeSet<BlockPos>>,
    /// The chunks where a box that players are counted in came or went since they were last looked at.
    fresh: BTreeSet<ChunkPos>,
    players: BTreeMap<PlayerId, Stood>,
    /// Those that have to count, and the last that did: the next goes on after it.
    looks: BTreeSet<BlockPos>,
    cursor: Option<BlockPos>,
    /// Those that wait for a tick, each once, and by when.
    waits: BTreeMap<BlockPos, (u32, Wait)>,
    turns: BTreeSet<(u32, BlockPos)>,
    /// Blocks changed for what they counted.
    pub made: u64,
    /// Changes put off: no room among the modified chunks, or a player in the way.
    pub put_off: u64,
    /// Blocks past [`MAX_SENSED_PER_CHUNK`].
    pub dropped: u64,
    /// Boxes compared with where a player is.
    pub compared: u64,
}

/// The chunks the box of `sensor`, at `pos`, is in.
fn chunks_of(sensor: &Sensor, pos: BlockPos) -> impl Iterator<Item = ChunkPos> {
    let (low, high) = sensor.cells(pos);
    let (low, high) = (low.chunk(), high.chunk());
    (low.x..=high.x).flat_map(move |x| {
        (low.y..=high.y).flat_map(move |y| (low.z..=high.z).map(move |z| ChunkPos::new(x, y, z)))
    })
}

impl SenseUpdates {
    /// The state of the one at `pos`, if one is there.
    pub(crate) fn state(&self, pos: BlockPos) -> Option<BlockId> {
        let (chunk, local) = pos.split();
        self.chunks.get(&chunk)?.get(&local).copied()
    }

    /// `block` is at `pos` from now on, whole in its cell; `None`: no such block.
    pub(crate) fn settled(&mut self, pos: BlockPos, block: Option<BlockId>) {
        let rules = Arc::clone(&self.rules);
        let block = block.filter(|&id| rules.sensor(id).is_some());
        let old = self.state(pos);
        if old == block {
            return;
        }
        let sensor = |id: Option<BlockId>| id.and_then(|id| rules.sensor(id));
        if let (Some(old), Some(new), Some(block)) = (sensor(old), sensor(block), block)
            && old.watches_as(new)
        {
            // It waits for what it did: the rest of its state is another, not what is around it.
            let (chunk, local) = pos.split();
            self.chunks.entry(chunk).or_default().insert(local, block);
            self.looks.insert(pos);
            return;
        }
        self.remove(pos);
        if let Some(block) = block {
            self.insert(pos, block);
        }
    }

    fn insert(&mut self, pos: BlockPos, block: BlockId) {
        let rules = Arc::clone(&self.rules);
        let Some(sensor) = rules.sensor(block) else {
            return;
        };
        let full = |chunk| {
            let over = self.over.get(&chunk);
            over.is_some_and(|over| over.len() >= MAX_SENSED_PER_CHUNK)
        };
        if let Some(chunk) = chunks_of(sensor, pos).find(|&chunk| full(chunk)) {
            if self.dropped == 0 {
                warn!(
                    ?pos,
                    ?chunk,
                    max = MAX_SENSED_PER_CHUNK,
                    "operator alert: too many blocks count what is in this chunk; those past the bound \
                     count nothing"
                );
            }
            self.dropped = self.dropped.saturating_add(1);
            return;
        }
        for chunk in chunks_of(sensor, pos) {
            self.over.entry(chunk).or_default().insert(pos);
            if sensor.counts == Counted::Players {
                self.fresh.insert(chunk);
            }
        }
        let (chunk, local) = pos.split();
        self.chunks.entry(chunk).or_default().insert(local, block);
        self.looks.insert(pos);
    }

    fn remove(&mut self, pos: BlockPos) {
        let (chunk, local) = pos.split();
        let Some(own) = self.chunks.get_mut(&chunk) else {
            return;
        };
        let Some(block) = own.remove(&local) else {
            return;
        };
        if own.is_empty() {
            self.chunks.remove(&chunk);
        }
        let rules = Arc::clone(&self.rules);
        if let Some(sensor) = rules.sensor(block) {
            for chunk in chunks_of(sensor, pos) {
                if let Some(over) = self.over.get_mut(&chunk) {
                    over.remove(&pos);
                    if over.is_empty() {
                        self.over.remove(&chunk);
                    }
                }
                if sensor.counts == Counted::Players {
                    self.fresh.insert(chunk);
                }
            }
        }
        self.looks.remove(&pos);
        self.calm(pos);
    }

    /// Those whose box is in `chunk` and that `is` says.
    fn over<'a>(
        &'a self,
        chunk: ChunkPos,
        is: impl Fn(BlockPos, &Sensor) -> bool + 'a,
    ) -> impl Iterator<Item = BlockPos> + 'a {
        let over = self.over.get(&chunk).into_iter().flatten().copied();
        over.filter(move |&pos| {
            let sensor = self.state(pos).and_then(|block| self.rules.sensor(block));
            sensor.is_some_and(|sensor| is(pos, sensor))
        })
    }

    /// The `players` are where they are now: those whose box one came into or left count again. A player
    /// gone left them all; one who did not move costs nothing, but where a box came or went.
    pub(crate) fn follow_players(&mut self, players: &[(PlayerId, Aabb)]) {
        let fresh = std::mem::take(&mut self.fresh);
        let mut before = std::mem::take(&mut self.players);
        if self.over.is_empty() {
            return;
        }
        for &(player, body) in players {
            let chunks: BTreeSet<ChunkPos> = body.cells().map(BlockPos::chunk).collect();
            let old = match before.remove(&player) {
                Some(old) if old.body == body && chunks.is_disjoint(&fresh) => {
                    self.players.insert(player, old);
                    continue;
                }
                Some(old) => old.boxes,
                None => BTreeSet::new(),
            };
            let mut compared = 0;
            let mut boxes = BTreeSet::new();
            for chunk in chunks {
                compared += self.over.get(&chunk).map_or(0, BTreeSet::len);
                boxes.extend(self.over(chunk, |pos, sensor| {
                    sensor.counts == Counted::Players && sensor.holds(pos, body)
                }));
            }
            let compared = u64::try_from(compared).unwrap_or(u64::MAX);
            self.compared = self.compared.saturating_add(compared);
            self.looks.extend(boxes.symmetric_difference(&old));
            self.players.insert(player, Stood { body, boxes });
        }
        self.looks
            .extend(before.into_values().flat_map(|gone| gone.boxes));
    }

    /// Something of the stacks in `cells` is another: those whose box holds one count again.
    pub(crate) fn stirred(&mut self, cells: impl IntoIterator<Item = BlockPos>) {
        let mut by_chunk: BTreeMap<ChunkPos, Vec<BlockPos>> = BTreeMap::new();
        for cell in cells {
            by_chunk.entry(cell.chunk()).or_default().push(cell);
        }
        for (chunk, cells) in by_chunk {
            if cells.len() > MOST_CELLS_LOOKED_FOR {
                self.known(chunk);
                continue;
            }
            let found: Vec<BlockPos> = self
                .over(chunk, |pos, sensor| {
                    let (low, high) = sensor.cells(pos);
                    sensor.counts != Counted::Players
                        && cells.iter().any(|cell| {
                            (low.x..=high.x).contains(&cell.x)
                                && (low.y..=high.y).contains(&cell.y)
                                && (low.z..=high.z).contains(&cell.z)
                        })
                })
                .collect();
            self.looks.extend(found);
        }
    }

    /// The stacks of `chunk` are known from now on: those whose box is there count again.
    pub(crate) fn known(&mut self, chunk: ChunkPos) {
        let found: Vec<BlockPos> = self
            .over(chunk, |_, sensor| sensor.counts != Counted::Players)
            .collect();
        self.looks.extend(found);
    }

    /// The next one that has to count at `now`, taken out, and why it waited for this tick
    /// if it did.
    pub(crate) fn next(&mut self, now: u32) -> Option<(BlockPos, Option<Wait>)> {
        if let Some(&(due, pos)) = self.turns.first()
            && due <= now
        {
            let why = self.calm(pos);
            self.looks.remove(&pos);
            return Some((pos, why));
        }
        let after = self.cursor.map_or(Bound::Unbounded, Bound::Excluded);
        let mut after = self.looks.range((after, Bound::Unbounded));
        let pos = *after.next().or_else(|| self.looks.first())?;
        self.looks.remove(&pos);
        self.cursor = Some(pos);
        Some((pos, None))
    }

    /// The one at `pos` counts again at `due`, or when it already was to for the same reason.
    pub(crate) fn wait(&mut self, pos: BlockPos, due: u32, why: Wait) {
        if self.waits.get(&pos).is_none_or(|&(_, old)| old != why) {
            self.calm(pos);
            self.waits.insert(pos, (due, why));
            self.turns.insert((due, pos));
        }
    }

    /// The one at `pos` waits for nothing any more: why it did.
    pub(crate) fn calm(&mut self, pos: BlockPos) -> Option<Wait> {
        let (due, why) = self.waits.remove(&pos)?;
        self.turns.remove(&(due, pos));
        Some(why)
    }

    /// `chunk` entered the world, its cells `counting` ([`SenseRules::scan`]) holding what `block` says.
    pub(crate) fn integrated(
        &mut self,
        chunk: ChunkPos,
        counting: &[LocalPos],
        block: impl Fn(BlockPos) -> Option<BlockId>,
    ) {
        for &local in counting {
            let pos = chunk.block(local);
            self.settled(pos, block(pos));
        }
    }

    /// Whether some block of the loaded chunks counts.
    pub(crate) fn has_any(&self) -> bool {
        !self.chunks.is_empty()
    }

    /// Blocks that have to count, now or later.
    #[must_use]
    pub fn len(&self) -> usize {
        self.looks.len() + self.waits.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.looks.is_empty() && self.waits.is_empty()
    }
}

impl Mechanism for SenseUpdates {
    type Rules = SenseRules;

    fn follow(&mut self, rules: &Arc<SenseRules>) {
        self.rules = Arc::clone(rules);
    }

    /// `chunk` left the world: so do its blocks. Those of others whose box is there go on: what they showed
    /// of it stands until its stacks are known again.
    fn unloaded(&mut self, chunk: ChunkPos) {
        let own = self.chunks.get(&chunk).into_iter().flatten();
        let own: Vec<BlockPos> = own.map(|(&local, _)| chunk.block(local)).collect();
        for pos in own {
            self.remove(pos);
        }
    }
}
