//! How strong a signal is all along the carriers around some cells: pure, bounded, and the same
//! whichever cell it begins at.
//!
//! What changed at a cell changes what carriers show up to so many steps from it, and what these show
//! comes from blocks that give no farther from them: the carriers within twice that many steps say all
//! of it. Their strengths are worked out from the blocks that give, the strongest first, so that each
//! carrier is settled once.

use std::collections::HashMap;
use std::ops::Range;

use game_voxel::{BlockId, BlockPos, ChunkPos};

use super::{Carrier, Met, Read, STRENGTHS, SignalRules};

/// What becomes of the carriers around some cells.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Network {
    /// It reaches this chunk, not loaded.
    Waits(ChunkPos),
    /// It has more carriers than it may.
    TooLarge,
    Known(Known),
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct Known {
    /// Those whose strength is now sure.
    pub settled: Vec<BlockPos>,
    /// Those among them that show another, by chunk and then by cell.
    pub writes: Vec<Write>,
}

/// A carrier that is to show another strength.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Write {
    pub at: BlockPos,
    pub was: BlockId,
    pub to: BlockId,
    /// How many rules it comes from: the fewest of the carriers it began at that it meets, through
    /// others. Two networks worked out together have nothing to do with each other.
    pub generation: u16,
}

/// One carrier of a network.
struct Node {
    at: BlockPos,
    block: BlockId,
    /// How many steps from the nearest of the cells it began at.
    steps: usize,
    level: u8,
    /// How many rules it comes from, once known.
    generation: Option<u16>,
    /// Its places in [`Nodes::meets`].
    meets: Range<usize>,
}

/// The carriers found, those of fewer steps first.
#[derive(Default)]
struct Nodes {
    all: Vec<Node>,
    /// Where each is among them. Looked up only, never walked: its order says nothing of the result.
    places: HashMap<BlockPos, usize>,
    /// The carriers each one meets, by their place, one node after the other.
    meets: Vec<usize>,
}

impl Nodes {
    /// The place of the carrier `block` at `at`, found `steps` from the start if it is a new one.
    fn add(&mut self, at: BlockPos, block: BlockId, steps: usize) -> usize {
        let new = self.all.len();
        let place = *self.places.entry(at).or_insert(new);
        if place == new {
            self.all.push(Node {
                at,
                block,
                steps,
                level: 0,
                generation: None,
                meets: 0..0,
            });
        }
        place
    }

    /// Each takes the fewest rules of those of `from` it meets, through others.
    fn come_from(&mut self, from: &[(BlockPos, u16)]) {
        let mut from = from.to_vec();
        from.sort_unstable_by_key(|&(_, generation)| generation);
        let mut next: Vec<usize> = Vec::new();
        for (at, generation) in from {
            next.extend(self.places.get(&at));
            while let Some(place) = next.pop() {
                let Some(node) = self.all.get_mut(place) else {
                    continue;
                };
                // Else it has fewer already.
                if node.generation.is_none() {
                    node.generation = Some(generation);
                    let meets = self.meets.get(node.meets.clone());
                    next.extend(meets.unwrap_or_default());
                }
            }
        }
    }
}

impl SignalRules {
    fn carrier_of(&self, block: BlockId) -> Option<&Carrier> {
        self.part(block)?.carries.as_ref()
    }

    /// The carriers around `from`, each with how many rules it comes from, no more than `most`, and how
    /// many were looked at.
    pub(crate) fn network(
        &self,
        from: &[(BlockPos, u16)],
        most: usize,
        read: impl Fn(BlockPos) -> Read,
    ) -> (Network, usize) {
        let mut nodes = Nodes::default();
        for &(at, _) in from {
            match read(at) {
                Err(chunk) => return (Network::Waits(chunk), nodes.all.len()),
                Ok(Some(cell)) if self.carrier(cell).is_some() => {
                    nodes.add(at, cell.first, 0);
                }
                Ok(_) => {}
            }
        }
        let farthest = 2 * self.reach;
        let mut met = Met::default();
        let mut next = 0;
        while let Some(&Node {
            at, block, steps, ..
        }) = nodes.all.get(next)
        {
            if nodes.all.len() > most {
                return (Network::TooLarge, next);
            }
            let Some(carrier) = self.carrier_of(block) else {
                next += 1;
                continue;
            };
            let fed = match self.look((block, carrier), at, &mut met, &read) {
                Ok(fed) => fed,
                Err(chunk) => return (Network::Waits(chunk), next),
            };
            let start = nodes.meets.len();
            for &(to, other) in &met.0 {
                let place = if steps < farthest {
                    Some(nodes.add(to, other, steps + 1))
                } else {
                    // Too far to say anything of those to settle, unless it is one already found.
                    nodes.places.get(&to).copied()
                };
                nodes.meets.extend(place);
            }
            let end = nodes.meets.len();
            if let Some(node) = nodes.all.get_mut(next) {
                node.level = fed;
                node.meets = start..end;
            }
            next += 1;
        }
        self.fill(&mut nodes);
        nodes.come_from(from);
        (Network::Known(self.settled(&nodes)), next)
    }

    /// Each carrier takes the strongest of what those it meets have, the strongest carriers first: none
    /// is changed once its turn has come, since a step always takes something.
    fn fill(&self, nodes: &mut Nodes) {
        let mut turns: [Vec<usize>; STRENGTHS] = Default::default();
        for (place, node) in nodes.all.iter().enumerate() {
            if let Some(turn) = turns.get_mut(usize::from(node.level)) {
                turn.push(place);
            }
        }
        for level in (1..STRENGTHS).rev() {
            let turn = turns.get_mut(level).map(std::mem::take).unwrap_or_default();
            for place in turn {
                let Some(node) = nodes.all.get(place) else {
                    continue;
                };
                // It has taken a stronger one since.
                if usize::from(node.level) != level {
                    continue;
                }
                for &other in nodes.meets.get(node.meets.clone()).unwrap_or_default() {
                    let Some(node) = nodes.all.get_mut(other) else {
                        continue;
                    };
                    let loss = self.carrier_of(node.block).map_or(0, |one| one.loss);
                    let comes = level.saturating_sub(usize::from(loss.max(1)));
                    if comes > usize::from(node.level) {
                        // Below `STRENGTHS`, which a byte holds.
                        node.level = u8::try_from(comes).unwrap_or(node.level);
                        if let Some(turn) = turns.get_mut(comes) {
                            turn.push(other);
                        }
                    }
                }
            }
        }
    }

    /// What is sure of `nodes` once filled.
    fn settled(&self, nodes: &Nodes) -> Known {
        let mut known = Known::default();
        for node in nodes.all.iter().take_while(|one| one.steps <= self.reach) {
            known.settled.push(node.at);
            let Some(carrier) = self.carrier_of(node.block) else {
                continue;
            };
            if carrier.level != node.level
                && let Some(&to) = carrier.shows.get(usize::from(node.level))
            {
                known.writes.push(Write {
                    at: node.at,
                    was: node.block,
                    to,
                    generation: node.generation.unwrap_or(0),
                });
            }
        }
        known.writes.sort_unstable_by_key(|write| write.at.split());
        known
    }
}
