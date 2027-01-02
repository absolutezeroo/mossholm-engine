//! The networks of connected blocks (`network`): cells of the loaded world joined where both offer a kind on
//! the face they share. Kept as cells change and chunks come and go, so that a script asks and is told without
//! anything being walked again. Nothing of it is saved.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ops::Bound;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use game_content::blocks::Networks as PackNetworks;
use game_voxel::{
    BlockId, BlockPos, BlockRegistry, ChunkPos, ChunkStorage, Face, LocalPos, registry::BlockType,
};

use crate::realm::Numbers;

/// The most members of a network one question gives.
pub(crate) const MEMBERS_READ: usize = 256;

/// What a block offers.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Offering {
    block: BlockType,
    /// Each kind, with the world's faces it is offered on.
    kinds: Vec<(u16, u8)>,
}

/// The blocks of a world that are in networks, on its ids.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct NetworkRules {
    /// The kinds' names, sorted: a kind is its place here.
    kinds: Vec<String>,
    /// By block id; empty when no block offers any kind.
    of: Vec<Option<Offering>>,
}

impl NetworkRules {
    /// The offers of `content` on `registry`'s ids. A type the registry lacks is none.
    #[must_use]
    pub fn new(content: &PackNetworks, registry: &BlockRegistry) -> Self {
        let mut all = Self::default();
        if content.is_empty() {
            return all;
        }
        let kinds: BTreeSet<&String> = content.values().flatten().map(|one| &one.kind).collect();
        all.kinds = kinds.into_iter().cloned().collect();
        let types: BTreeMap<BlockType, _> = content
            .iter()
            .filter_map(|(name, offers)| Some((registry.type_of(name)?, offers)))
            .collect();
        all.of = vec![None; registry.len()];
        for id in registry.ids() {
            let (Some(block), Some(state), Some(slot)) = (
                registry.block_type(id),
                registry.state_index(id),
                all.of.get_mut(usize::from(id.0)),
            ) else {
                continue;
            };
            let Some(offers) = types.get(&block) else {
                continue;
            };
            let kinds = offers.iter().filter_map(|offer| {
                let kind = all.kinds.binary_search(&offer.kind).ok()?;
                let sides = *offer.sides.get(usize::from(state))?;
                Some((u16::try_from(kind).ok()?, sides))
            });
            *slot = Some(Offering {
                block,
                kinds: kinds.collect(),
            });
        }
        all
    }

    fn offering(&self, block: BlockId) -> Option<&Offering> {
        self.of.get(usize::from(block.0))?.as_ref()
    }

    /// The cells of a chunk that comes whose blocks are in a network.
    pub(crate) fn scan(&self, blocks: &ChunkStorage) -> Vec<LocalPos> {
        let offers = |id: BlockId| self.offering(id).is_some();
        if self.of.is_empty() || !blocks.may_hold(offers) {
            return Vec::new();
        }
        LocalPos::all()
            .filter(|&at| offers(blocks.get(at)))
            .collect()
    }
}

/// A cell's part in the network of one kind.
#[derive(Debug)]
struct Node {
    network: u32,
    block: BlockType,
    sides: u8,
}

#[derive(Default, Debug)]
struct Network {
    kind: u16,
    members: BTreeSet<BlockPos>,
    /// The same, by their block.
    of: BTreeMap<BlockType, BTreeSet<BlockPos>>,
}

impl Network {
    fn insert(&mut self, pos: BlockPos, block: BlockType) {
        self.members.insert(pos);
        self.of.entry(block).or_default().insert(pos);
    }

    fn remove(&mut self, pos: BlockPos, block: BlockType) {
        self.members.remove(&pos);
        if let Some(cells) = self.of.get_mut(&block) {
            cells.remove(&pos);
            if cells.is_empty() {
                self.of.remove(&block);
            }
        }
    }
}

/// A network that changed: its number, its kind, and the first cell of each block in it.
pub(crate) struct ChangedNetwork {
    pub network: u32,
    pub kind: String,
    pub cells: Vec<BlockPos>,
}

#[derive(Default, Debug)]
struct Graph {
    rules: Arc<NetworkRules>,
    nodes: BTreeMap<(BlockPos, u16), Node>,
    networks: BTreeMap<u32, Network>,
    /// The cells that have a node, by chunk.
    chunks: BTreeMap<ChunkPos, BTreeSet<BlockPos>>,
    /// Counted with those of the other realms.
    numbers: Numbers,
    /// The networks to tell of, all of them there.
    changed: BTreeSet<u32>,
    /// While set, what changes is nothing to tell of.
    quiet: bool,
}

/// The networks of a world. A handle: what a script reads is the one the tick keeps.
#[derive(Clone, Default, Debug)]
pub struct Networks(Arc<Mutex<Graph>>);

impl Networks {
    fn graph(&self) -> MutexGuard<'_, Graph> {
        // Never waited on: the schedule keeps those that hold it apart.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// None yet, of another realm: theirs are counted with these.
    pub(crate) fn beside(&self) -> Self {
        let numbers = self.graph().numbers.shared();
        Self(Arc::new(Mutex::new(Graph {
            numbers,
            ..Graph::default()
        })))
    }

    pub(crate) fn follow(&self, rules: &Arc<NetworkRules>) {
        self.graph().rules = Arc::clone(rules);
    }

    /// Each of `cells` holds that block now, `None` for none that is loaded. What holds the
    /// same as before changes nothing.
    pub(crate) fn set(&self, cells: impl IntoIterator<Item = (BlockPos, Option<BlockId>)>) {
        self.graph().set(cells);
    }

    /// [`Self::set`], with nobody told of the networks these change.
    pub(crate) fn set_quietly(&self, cells: impl IntoIterator<Item = (BlockPos, Option<BlockId>)>) {
        let mut graph = self.graph();
        graph.quiet = true;
        graph.set(cells);
        graph.quiet = false;
    }

    /// The chunk left the world: its cells leave their networks.
    pub(crate) fn unloaded(&self, chunk: ChunkPos) {
        let mut graph = self.graph();
        let cells = graph.chunks.get(&chunk).cloned().unwrap_or_default();
        graph.set(cells.into_iter().map(|pos| (pos, None)));
    }

    /// The network of `kind` the block at `pos` is in.
    pub(crate) fn at(&self, pos: BlockPos, kind: &str) -> Option<u32> {
        let graph = self.graph();
        let kind = graph
            .rules
            .kinds
            .binary_search_by(|one| one.as_str().cmp(kind));
        let node = graph.nodes.get(&(pos, u16::try_from(kind.ok()?).ok()?));
        node.map(|node| node.network)
    }

    pub(crate) fn has(&self, network: u32) -> bool {
        self.graph().networks.contains_key(&network)
    }

    /// The blocks of `network`, or those of `block` alone.
    pub(crate) fn count(&self, network: u32, block: Option<BlockType>) -> u32 {
        let graph = self.graph();
        let cells = graph.networks.get(&network).and_then(|held| match block {
            Some(block) => held.of.get(&block),
            None => Some(&held.members),
        });
        cells.map_or(0, |cells| u32::try_from(cells.len()).unwrap_or(u32::MAX))
    }

    /// Where the blocks of `network` are, or those of `block` alone: [`MEMBERS_READ`] at most,
    /// in the order of their places, those after `after`.
    pub(crate) fn members(
        &self,
        network: u32,
        block: Option<BlockType>,
        after: Option<BlockPos>,
    ) -> Vec<BlockPos> {
        let graph = self.graph();
        let cells = graph.networks.get(&network).and_then(|held| match block {
            Some(block) => held.of.get(&block),
            None => Some(&held.members),
        });
        let from = after.map_or(Bound::Unbounded, Bound::Excluded);
        let cells = cells
            .into_iter()
            .flat_map(|cells| cells.range((from, Bound::Unbounded)));
        cells.copied().take(MEMBERS_READ).collect()
    }

    /// The networks that changed since the last taking and are still there.
    pub(crate) fn take_changed(&self) -> Vec<ChangedNetwork> {
        let mut graph = self.graph();
        let changed = std::mem::take(&mut graph.changed);
        changed
            .into_iter()
            .filter_map(|network| {
                let held = graph.networks.get(&network)?;
                let kind = graph.rules.kinds.get(usize::from(held.kind))?.clone();
                let cells = held.of.values().filter_map(|cells| cells.first().copied());
                Some(ChangedNetwork {
                    network,
                    kind,
                    cells: cells.collect(),
                })
            })
            .collect()
    }
}

/// The bit of `face` in a node's sides.
const fn bit(face: Face) -> u8 {
    1 << face as u8
}

impl Graph {
    fn set(&mut self, cells: impl IntoIterator<Item = (BlockPos, Option<BlockId>)>) {
        let rules = Arc::clone(&self.rules);
        // Every cell leaves before any joins, and the cuts are looked for once: a whole
        // chunk going is one walk a network, not one a cell.
        let mut cut: BTreeMap<u32, BTreeSet<BlockPos>> = BTreeMap::new();
        let mut joining = BTreeMap::new();
        for (pos, block) in cells {
            let offering = block.and_then(|block| rules.offering(block));
            let offers = offering.map_or(&[][..], |offering| &offering.kinds);
            let held: Vec<(u16, u8)> = (self.nodes.range((pos, 0)..=(pos, u16::MAX)))
                .map(|(&(_, kind), node)| (kind, node.sides))
                .collect();
            // One whose kind or faces are no longer offered leaves.
            for kept in held.iter().filter(|held| !offers.contains(held)) {
                self.remove(pos, kept.0, &mut cut);
            }
            if let Some(offering) = offering {
                for &(kind, sides) in &offering.kinds {
                    joining.insert((pos, kind), (offering.block, sides));
                }
            }
        }
        for (network, beside) in cut {
            self.split(network, beside);
        }
        for ((pos, kind), (block, sides)) in joining {
            match self.nodes.get_mut(&(pos, kind)) {
                // It stayed: only its block may be another, with the same faces.
                Some(node) if node.block != block => {
                    let (network, was) = (node.network, node.block);
                    node.block = block;
                    if let Some(held) = self.networks.get_mut(&network) {
                        held.remove(pos, was);
                        held.insert(pos, block);
                        self.mark(network);
                    }
                }
                Some(_) => {}
                None => self.join(pos, kind, block, sides),
            }
        }
    }

    /// The cells joined to one at `pos` that offers `kind` on `sides`.
    fn beside(&self, pos: BlockPos, kind: u16, sides: u8) -> Vec<BlockPos> {
        Face::ALL
            .into_iter()
            .filter(|&face| sides & bit(face) != 0)
            .filter_map(|face| {
                let at = face.neighbor(pos);
                let node = self.nodes.get(&(at, kind))?;
                (node.sides & bit(face.opposite()) != 0).then_some(at)
            })
            .collect()
    }

    fn mark(&mut self, network: u32) {
        if !self.quiet {
            self.changed.insert(network);
        }
    }

    /// Takes a network that has no cell left, or gave them all to another, out.
    fn drop_network(&mut self, network: u32) -> bool {
        self.networks.remove(&network);
        self.changed.remove(&network)
    }

    fn remove(&mut self, pos: BlockPos, kind: u16, cut: &mut BTreeMap<u32, BTreeSet<BlockPos>>) {
        let Some(node) = self.nodes.remove(&(pos, kind)) else {
            return;
        };
        let beside = self.beside(pos, kind, node.sides);
        cut.entry(node.network).or_default().extend(beside);
        if let Some(held) = self.networks.get_mut(&node.network) {
            held.remove(pos, node.block);
        }
        self.mark(node.network);
        let others = self.nodes.range((pos, 0)..=(pos, u16::MAX)).next();
        if others.is_none()
            && let Some(cells) = self.chunks.get_mut(&pos.chunk())
        {
            cells.remove(&pos);
            if cells.is_empty() {
                self.chunks.remove(&pos.chunk());
            }
        }
    }

    fn start(&mut self, kind: u16) -> u32 {
        let number = self.numbers.give_around().wrapping_add(1);
        let held = Network {
            kind,
            ..Network::default()
        };
        self.networks.insert(number, held);
        number
    }

    /// Moves `cells` from the network `from` to `to`.
    fn carry(&mut self, from: u32, to: u32, cells: impl IntoIterator<Item = BlockPos>) {
        let Some(kind) = self.networks.get(&to).map(|held| held.kind) else {
            return;
        };
        for pos in cells {
            let Some(node) = self.nodes.get_mut(&(pos, kind)) else {
                continue;
            };
            node.network = to;
            let block = node.block;
            if let Some(held) = self.networks.get_mut(&from) {
                held.remove(pos, block);
            }
            if let Some(held) = self.networks.get_mut(&to) {
                held.insert(pos, block);
            }
        }
        self.mark(to);
    }

    /// Puts a cell in the network beside it, the largest of those it joins taking the others.
    fn join(&mut self, pos: BlockPos, kind: u16, block: BlockType, sides: u8) {
        let beside: BTreeSet<u32> = (self.beside(pos, kind, sides).into_iter())
            .filter_map(|at| self.nodes.get(&(at, kind)).map(|node| node.network))
            .collect();
        let size = |network: &u32| {
            self.networks
                .get(network)
                .map_or(0, |held| held.members.len())
        };
        let largest = beside
            .iter()
            .copied()
            .max_by_key(|network| (size(network), Reverse(*network)));
        let network = largest.unwrap_or_else(|| self.start(kind));
        for other in beside.into_iter().filter(|&other| other != network) {
            let cells = self.networks.get(&other).map(|held| held.members.clone());
            self.carry(other, network, cells.unwrap_or_default());
            // What was to be told of the one is to be told of the other.
            if self.drop_network(other) {
                self.changed.insert(network);
            }
        }
        let node = Node {
            network,
            block,
            sides,
        };
        self.nodes.insert((pos, kind), node);
        if let Some(held) = self.networks.get_mut(&network) {
            held.insert(pos, block);
        }
        self.chunks.entry(pos.chunk()).or_default().insert(pos);
        self.mark(network);
    }

    /// Gives a number of its own to each piece of `network` that the removals cut off, the
    /// largest keeping the network's. `beside`: the cells that were joined to those removed, so
    /// that each piece holds one. They are walked in turn, a cell each: walks that meet are one
    /// piece, and the work ends when a single one is left unfinished.
    fn split(&mut self, network: u32, beside: BTreeSet<BlockPos>) {
        let Some(held) = self.networks.get(&network) else {
            return;
        };
        let (kind, size) = (held.kind, held.members.len());
        if size == 0 {
            self.drop_network(network);
            return;
        }
        let seeds: Vec<BlockPos> = beside
            .into_iter()
            .filter(|&pos| self.nodes.contains_key(&(pos, kind)))
            .collect();
        if seeds.len() < 2 {
            return;
        }
        let mut walks = Walks::new(&seeds);
        while walks.live > 1 && self.step(&mut walks, kind) {}
        let finished: usize = walks.pieces.iter().map(Vec::len).sum();
        let largest = walks.pieces.iter().map(Vec::len).max().unwrap_or(0);
        // What is left is one piece, of all the cells the finished ones do not hold. It keeps
        // the number unless a finished piece is larger: then it is walked to its end, which
        // costs less than that piece did.
        if size.saturating_sub(finished) < largest {
            while self.step(&mut walks, kind) {}
        }
        let mut pieces = walks.pieces;
        if size.saturating_sub(finished) < largest
            && let Some((keeps, _)) = pieces
                .iter()
                .enumerate()
                .max_by_key(|(at, piece)| (piece.len(), Reverse(*at)))
        {
            pieces.swap_remove(keeps);
        }
        let told = self.changed.contains(&network);
        for piece in pieces {
            let other = self.start(kind);
            self.carry(network, other, piece);
            if told {
                self.changed.insert(other);
            }
        }
    }

    /// Walks one cell of the next walk in turn. `false` when none is left.
    fn step(&self, walks: &mut Walks, kind: u16) -> bool {
        let Some(walk) = walks.turn.pop_front() else {
            return false;
        };
        // Met by another since its last turn: that one has what was left of it.
        if walks.root(walk) != walk {
            return true;
        }
        let Some(at) = walks.ahead.get_mut(walk).and_then(VecDeque::pop_front) else {
            let piece = walks.found.get_mut(walk).map(std::mem::take);
            walks.pieces.push(piece.unwrap_or_default());
            walks.live = walks.live.saturating_sub(1);
            return true;
        };
        let sides = self.nodes.get(&(at, kind)).map_or(0, |node| node.sides);
        for next in self.beside(at, kind, sides) {
            walks.reach(walk, next);
        }
        walks.turn.push_back(walk);
        true
    }
}

/// The walks of a cut network, one from each cell beside what was removed.
struct Walks {
    /// Each walk's: itself, or the walk it met.
    met: Vec<usize>,
    /// The cells each has still to leave.
    ahead: Vec<VecDeque<BlockPos>>,
    /// The cells each reached.
    found: Vec<Vec<BlockPos>>,
    reached: BTreeMap<BlockPos, usize>,
    turn: VecDeque<usize>,
    /// Walks that have cells ahead and met no other.
    live: usize,
    /// The cells of those that ended: each a whole piece.
    pieces: Vec<Vec<BlockPos>>,
}

impl Walks {
    fn new(seeds: &[BlockPos]) -> Self {
        Self {
            met: (0..seeds.len()).collect(),
            ahead: seeds.iter().map(|&at| VecDeque::from([at])).collect(),
            found: seeds.iter().map(|&at| vec![at]).collect(),
            reached: seeds.iter().copied().zip(0..).collect(),
            turn: (0..seeds.len()).collect(),
            live: seeds.len(),
            pieces: Vec::new(),
        }
    }

    fn root(&self, mut walk: usize) -> usize {
        while let Some(&other) = self.met.get(walk)
            && other != walk
        {
            walk = other;
        }
        walk
    }

    fn reach(&mut self, walk: usize, at: BlockPos) {
        let Some(&other) = self.reached.get(&at) else {
            self.reached.insert(at, walk);
            if let (Some(ahead), Some(found)) = (self.ahead.get_mut(walk), self.found.get_mut(walk))
            {
                ahead.push_back(at);
                found.push(at);
            }
            return;
        };
        let other = self.root(other);
        if other == walk {
            return;
        }
        // The same piece: this one goes on for both.
        if let Some(met) = self.met.get_mut(other) {
            *met = walk;
        }
        let mut ahead = self
            .ahead
            .get_mut(other)
            .map(std::mem::take)
            .unwrap_or_default();
        let mut found = self
            .found
            .get_mut(other)
            .map(std::mem::take)
            .unwrap_or_default();
        if let (Some(mine), Some(all)) = (self.ahead.get_mut(walk), self.found.get_mut(walk)) {
            // The smaller is moved into the larger.
            if mine.len() < ahead.len() {
                std::mem::swap(mine, &mut ahead);
            }
            mine.append(&mut ahead);
            if all.len() < found.len() {
                std::mem::swap(all, &mut found);
            }
            all.append(&mut found);
        }
        self.live = self.live.saturating_sub(1);
    }
}

#[cfg(test)]
mod tests;
