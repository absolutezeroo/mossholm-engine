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

/// The blocks that count, and counters since the start. Ticks count from the server's start.
#[derive(Default, Debug)]
pub struct SenseUpdates {
    pub rules: Arc<SenseRules>,
    /// The state of each, by chunk. Never an empty entry.
    chunks: BTreeMap<ChunkPos, BTreeMap<LocalPos, BlockId>>,
    /// Those whose box is in each chunk, theirs or another. Never an empty entry.
    over: BTreeMap<ChunkPos, BTreeSet<BlockPos>>,
    /// The boxes each player is in. Never an empty entry.
    inside: BTreeMap<PlayerId, BTreeSet<BlockPos>>,
    /// Those that have to count, and the last that did: the next goes on after it.
    looks: BTreeSet<BlockPos>,
    cursor: Option<BlockPos>,
    /// Those that wait for a tick, each once, and by when.
    waits: BTreeMap<BlockPos, u32>,
    turns: BTreeSet<(u32, BlockPos)>,
    /// Blocks changed for what they counted.
    pub made: u64,
    /// Changes put off: no room among the modified chunks, or a player in the way.
    pub put_off: u64,
    /// Blocks past [`MAX_SENSED_PER_CHUNK`].
    pub dropped: u64,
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
        if self.state(pos) != block {
            self.remove(pos);
            if let Some(block) = block {
                self.insert(pos, block);
            }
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
        for chunk in rules
            .sensor(block)
            .into_iter()
            .flat_map(|sensor| chunks_of(sensor, pos))
        {
            if let Some(over) = self.over.get_mut(&chunk) {
                over.remove(&pos);
                if over.is_empty() {
                    self.over.remove(&chunk);
                }
            }
        }
        self.looks.remove(&pos);
        self.calm(pos);
    }

    /// Those whose box is in `chunk` and that `counts` says.
    fn over<'a>(
        &'a self,
        chunk: ChunkPos,
        counts: impl Fn(&Sensor) -> bool + 'a,
    ) -> impl Iterator<Item = BlockPos> + 'a {
        let over = self.over.get(&chunk).into_iter().flatten().copied();
        over.filter(move |&pos| {
            let sensor = self.state(pos).and_then(|block| self.rules.sensor(block));
            sensor.is_some_and(&counts)
        })
    }

    /// The `players` are where they are now: those whose box one came into or left count again. A player
    /// gone left them all.
    pub(crate) fn follow_players(&mut self, players: &[(PlayerId, Aabb)]) {
        let mut inside = BTreeMap::new();
        if !self.over.is_empty() {
            for &(player, body) in players {
                let chunks: BTreeSet<ChunkPos> = body.cells().map(BlockPos::chunk).collect();
                let boxes: BTreeSet<BlockPos> = (chunks.into_iter())
                    .flat_map(|chunk| self.over(chunk, |sensor| sensor.counts == Counted::Players))
                    .filter(|&pos| {
                        let sensor = self.state(pos).and_then(|block| self.rules.sensor(block));
                        sensor.is_some_and(|sensor| sensor.holds(pos, body))
                    })
                    .collect();
                if !boxes.is_empty() {
                    inside.insert(player, boxes);
                }
            }
        }
        let before = std::mem::replace(&mut self.inside, inside);
        let none = BTreeSet::new();
        for (player, boxes) in &self.inside {
            let old = before.get(player).unwrap_or(&none);
            self.looks.extend(boxes.symmetric_difference(old));
        }
        let gone = before
            .iter()
            .filter(|&(player, _)| !self.inside.contains_key(player));
        self.looks.extend(gone.flat_map(|(_, boxes)| boxes));
    }

    /// Something of the stacks in the cell `cell` is another: those whose box holds it count again.
    pub(crate) fn stirred(&mut self, cell: BlockPos) {
        let within = |low: i32, at: i32, high: i32| (low..=high).contains(&at);
        let found: Vec<BlockPos> = self
            .over(cell.chunk(), |sensor| sensor.counts != Counted::Players)
            .filter(|&pos| {
                let sensor = self.state(pos).and_then(|block| self.rules.sensor(block));
                sensor.is_some_and(|sensor| {
                    let (low, high) = sensor.cells(pos);
                    within(low.x, cell.x, high.x)
                        && within(low.y, cell.y, high.y)
                        && within(low.z, cell.z, high.z)
                })
            })
            .collect();
        self.looks.extend(found);
    }

    /// The stacks of `chunk` are known from now on: those whose box is there count again.
    pub(crate) fn known(&mut self, chunk: ChunkPos) {
        let found: Vec<BlockPos> = self
            .over(chunk, |sensor| sensor.counts != Counted::Players)
            .collect();
        self.looks.extend(found);
    }

    /// The next one that has to count at `now`, taken out; whether it waited for this tick.
    pub(crate) fn next(&mut self, now: u32) -> Option<(BlockPos, bool)> {
        if let Some(&(due, pos)) = self.turns.first()
            && due <= now
        {
            self.calm(pos);
            self.looks.remove(&pos);
            return Some((pos, true));
        }
        let after = self.cursor.map_or(Bound::Unbounded, Bound::Excluded);
        let mut after = self.looks.range((after, Bound::Unbounded));
        let pos = *after.next().or_else(|| self.looks.first())?;
        self.looks.remove(&pos);
        self.cursor = Some(pos);
        Some((pos, false))
    }

    /// The one at `pos` counts again at `due`, or when it already was to.
    pub(crate) fn wait(&mut self, pos: BlockPos, due: u32) {
        if !self.waits.contains_key(&pos) {
            self.waits.insert(pos, due);
            self.turns.insert((due, pos));
        }
    }

    /// The one at `pos` waits for nothing.
    pub(crate) fn calm(&mut self, pos: BlockPos) {
        if let Some(due) = self.waits.remove(&pos) {
            self.turns.remove(&(due, pos));
        }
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
