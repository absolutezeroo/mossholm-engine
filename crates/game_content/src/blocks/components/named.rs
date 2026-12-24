//! What the packs' names lead to: what is known of a block another one names, and which block turns
//! into which.

use std::collections::{BTreeMap, BTreeSet};

use super::Component;
use super::fluid::{FluidTurns, is_fluid, type_flooding};
use crate::blocks::BlockEntry;

/// What turns into what, by type name: by the reactions of every pack ([`Turned::of`]), or by its
/// blocks' losses ([`losses`](super::losses)), or by the covers that take them ([`Covers`](super::Covers)).
#[derive(Default, Debug)]
pub(in crate::blocks) struct Turned(BTreeMap<String, BTreeSet<String>>);

impl Turned {
    pub(in crate::blocks) fn of<'a>(blocks: impl Iterator<Item = &'a BlockEntry>) -> Self {
        let mut turned = Self::default();
        for block in blocks {
            for placed in &block.components {
                let Component::Fluid { reactions, .. } = &placed.component else {
                    continue;
                };
                for reaction in reactions {
                    let from = match reaction.turns {
                        FluidTurns::Own => &block.name,
                        FluidTurns::Other => &reaction.with,
                    };
                    for given in &reaction.gives.0 {
                        turned.add(from, &given.name);
                    }
                }
            }
        }
        turned
    }

    pub(super) fn add(&mut self, from: &str, into: &str) {
        let known = self.0.entry(from.to_owned()).or_default();
        known.insert(into.to_owned());
    }

    /// Whether `from` is `to` or is turned into it, however many turns later.
    pub(super) fn leads(&self, from: &str, to: &str) -> bool {
        self.reached(from).contains(to)
    }

    /// `from`, and all it is turned into, however many turns later.
    pub(super) fn reached<'a>(&'a self, from: &'a str) -> BTreeSet<&'a str> {
        let mut seen = BTreeSet::from([from]);
        let mut next = vec![from];
        while let Some(name) = next.pop() {
            for into in self.0.get(name).into_iter().flatten() {
                if seen.insert(into) {
                    next.push(into);
                }
            }
        }
        seen
    }
}

/// What a fluid's reaction, `floodable` and `becomes` need to know of a block they name.
#[derive(Clone, Copy, Debug)]
pub(in crate::blocks) struct Named<'a> {
    pub(super) block: &'a BlockEntry,
    pub(super) fluid: bool,
    /// Whether a fluid may wash it away.
    pub(super) floodable: bool,
    /// A component by which the block would not stay where a reaction makes it.
    pub(super) fleeting: Option<&'static str>,
}

impl<'a> Named<'a> {
    pub(in crate::blocks) fn of(block: &'a BlockEntry) -> Self {
        let lists = block
            .permutations
            .iter()
            .map(|permutation| &permutation.components);
        let fleeting = ["floodable", "requires_support", "holds_fluid", "multi_cell"];
        Self {
            block,
            fluid: is_fluid(block),
            floodable: type_flooding(block).is_some(),
            fleeting: std::iter::once(&block.components)
                .chain(lists)
                .flatten()
                .map(|placed| placed.component.name())
                .find(|name| fleeting.contains(name)),
        }
    }
}
