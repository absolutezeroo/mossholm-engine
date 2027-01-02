//! The pass on its grid, in whole numbers: the sea told from ponds, the flood that gives each
//! node the one it drains to, and what follows from that order.
//!
//! The flood is Barnes, Lehman and Mulla's fourth algorithm (2014): the lowest waiting node is
//! taken, and claims its neighbours not reached yet. Heights are left as they are, so a hollow is
//! crossed along its bottom and its wall cut, never filled to the brim first. Of equal nodes the
//! first to wait goes first, which makes the order total: no tie depends on anything else.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// The nodes around `node` on a square grid, those sharing a side first.
fn around(node: usize, side: usize) -> impl Iterator<Item = usize> {
    const STEPS: [(isize, isize); 8] = [
        (-1, 0),
        (1, 0),
        (0, -1),
        (0, 1),
        (-1, -1),
        (1, -1),
        (-1, 1),
        (1, 1),
    ];
    let (x, z) = (node % side, node / side);
    STEPS.into_iter().filter_map(move |(dx, dz)| {
        let (x, z) = (x.checked_add_signed(dx)?, z.checked_add_signed(dz)?);
        (x < side && z < side).then_some(x + z * side)
    })
}

/// Where fluid leaves: the sea, or the world's edge when there is none.
pub(super) struct Outlets {
    sea: Box<[bool]>,
}

impl Outlets {
    /// The sea among the `wet` nodes: the bodies of at least `least` nodes, joined by their sides
    /// and corners, and those that meet the world's edge.
    pub(super) fn new(wet: &[bool], side: usize, least: usize) -> Self {
        let mut sea = vec![false; wet.len()].into_boxed_slice();
        let mut seen = vec![false; wet.len()];
        let mut body = Vec::new();
        for start in 0..wet.len() {
            if !wet[start] || seen[start] {
                continue;
            }
            body.clear();
            body.push(start);
            seen[start] = true;
            let mut edge = false;
            let mut next = 0;
            while let Some(&node) = body.get(next) {
                next += 1;
                edge |= is_edge(node, side);
                for beside in around(node, side) {
                    if wet[beside] && !seen[beside] {
                        seen[beside] = true;
                        body.push(beside);
                    }
                }
            }
            if edge || body.len() >= least {
                for &node in &body {
                    sea[node] = true;
                }
            }
        }
        Self { sea }
    }

    pub(super) fn is_sea(&self, node: usize) -> bool {
        self.sea[node]
    }
}

fn is_edge(node: usize, side: usize) -> bool {
    let (x, z) = (node % side, node / side);
    x == 0 || z == 0 || x + 1 == side || z + 1 == side
}

/// Which node each one drains to, and the order the flood took them in.
pub(super) struct Flood {
    /// Itself for an outlet.
    receivers: Box<[u32]>,
    /// Every node that is not sea, each after the one it drains to.
    sequence: Box<[u32]>,
}

impl Flood {
    /// Climbs from the outlets over `side × side` nodes, the lowest `order` first.
    pub(super) fn climb(order: &[i32], outlets: &Outlets, side: usize) -> Self {
        const NONE: u32 = u32::MAX;
        let mut receivers = vec![NONE; order.len()].into_boxed_slice();
        let mut waiting = BinaryHeap::new();
        let mut arrived = 0_u32;
        let mut wait = |waiting: &mut BinaryHeap<_>, node: usize| {
            waiting.push(Reverse((order[node], arrived, node as u32)));
            arrived += 1;
        };
        let any_sea = outlets.sea.contains(&true);
        for node in 0..order.len() {
            let sea = outlets.sea[node];
            if sea || (!any_sea && is_edge(node, side)) {
                receivers[node] = node as u32;
                // The open sea reaches nothing.
                if !sea || around(node, side).any(|beside| !outlets.sea[beside]) {
                    wait(&mut waiting, node);
                }
            }
        }
        let mut sequence = Vec::with_capacity(order.len());
        while let Some(Reverse((_, _, node))) = waiting.pop() {
            if !outlets.sea[node as usize] {
                sequence.push(node);
            }
            for beside in around(node as usize, side) {
                if receivers[beside] == NONE {
                    receivers[beside] = node;
                    wait(&mut waiting, beside);
                }
            }
        }
        Self {
            receivers,
            sequence: sequence.into(),
        }
    }

    pub(super) fn receiver(&self, node: u32) -> u32 {
        self.receivers[node as usize]
    }

    pub(super) fn sequence(&self) -> &[u32] {
        &self.sequence
    }

    /// Each node with the one it drains to, from the sources down; an outlet is left out.
    fn down(&self) -> impl Iterator<Item = (usize, usize)> {
        self.up().rev()
    }

    /// Each node with the one it drains to, from the outlets up.
    fn up(&self) -> impl DoubleEndedIterator<Item = (usize, usize)> {
        self.sequence
            .iter()
            .map(|&node| (node as usize, self.receivers[node as usize] as usize))
            .filter(|(node, receiver)| node != receiver)
    }

    /// The node each one drains to in the end: itself for an outlet.
    pub(super) fn ends(&self) -> Box<[u32]> {
        let mut ends = self.receivers.clone();
        for (node, receiver) in self.up() {
            ends[node] = ends[receiver];
        }
        ends
    }

    /// What each node gives and receives in all.
    pub(super) fn gather(&self, supply: &[u32]) -> Box<[u32]> {
        let mut gathered: Box<[u32]> = supply.into();
        for (node, receiver) in self.down() {
            gathered[receiver] = gathered[receiver].saturating_add(gathered[node]);
        }
        gathered
    }

    /// Where the fluid stands: as low as lets everything above drain, but never more than
    /// `max_cut` under the `ground` nor under the sea; so at least as high as downstream.
    pub(super) fn levels(
        &self,
        ground: &[i32],
        outlets: &Outlets,
        max_cut: i32,
        sea_level: i32,
    ) -> Box<[i32]> {
        let mut levels: Box<[i32]> = ground.into();
        for (node, receiver) in self.down() {
            levels[receiver] = levels[receiver].min(levels[node]);
        }
        let bound = |lowest: i32, node: usize| lowest.max(ground[node] - max_cut).max(sea_level);
        for node in 0..levels.len() {
            if outlets.sea[node] {
                levels[node] = sea_level;
            } else if self.receivers[node] as usize == node {
                levels[node] = bound(levels[node], node);
            }
        }
        for (node, receiver) in self.up() {
            levels[node] = bound(levels[node], node).max(levels[receiver]);
        }
        levels
    }

    /// The nodes a course runs through: those gathering `least`, but for the courses, and the
    /// branches of one, of fewer than `length` steps (a diagonal one counts for 1.4).
    pub(super) fn courses(&self, gathered: &[u32], least: u32, length: u32) -> Box<[bool]> {
        let side = gathered.len().isqrt();
        let step = |node: usize, receiver: usize| -> u32 {
            let straight = node % side == receiver % side || node / side == receiver / side;
            if straight { 10 } else { 14 }
        };
        let length = length.saturating_mul(10);
        // The longest way up from each node, and the largest of the nodes draining to it.
        let mut above = vec![0_u32; gathered.len()];
        let mut main: Vec<Option<usize>> = vec![None; gathered.len()];
        for (node, receiver) in self.down().filter(|&(node, _)| gathered[node] >= least) {
            above[receiver] = above[receiver].max(above[node] + step(node, receiver));
            let larger = main[receiver].is_none_or(|known| gathered[node] > gathered[known]);
            if larger {
                main[receiver] = Some(node);
            }
        }
        let mut kept = vec![false; gathered.len()].into_boxed_slice();
        for (node, receiver) in self.up().filter(|&(node, _)| gathered[node] >= least) {
            let long = above[node] + step(node, receiver) >= length;
            let ends = self.receivers[receiver] as usize == receiver;
            kept[node] = if ends {
                long
            } else {
                kept[receiver] && (long || main[receiver] == Some(node))
            };
        }
        kept
    }
}

#[cfg(test)]
mod tests;
