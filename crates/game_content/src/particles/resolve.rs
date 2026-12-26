//! What the states of a registry give off by themselves.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use game_voxel::registry::BlockType;
use game_voxel::{BlockId, BlockRegistry, Face};

use super::{BlockEvent, Effect, GivenOff, Neighbour, Particles, Side};
use crate::appearance::{file_name_of, meets, state_values};
use crate::blocks::turn_of;

/// An effect a state gives off by itself.
#[derive(Clone, PartialEq, Debug)]
pub struct Given {
    pub effect: Arc<Effect>,
    /// How often it starts, a second and a block.
    pub per_s: f32,
    /// The faces it may start on, one each time; none: inside.
    pub faces: &'static [Face],
    /// From the corner of its cell, in blocks: in place of the whole of the inside or of the face.
    pub point: Option<[f32; 3]>,
    /// Whether the cell on that side must have nothing solid.
    pub open: bool,
    /// All of them must be there.
    pub needs: Vec<Need>,
}

/// What must be on one of some sides of a block.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Need {
    pub faces: &'static [Face],
    /// Shared by the states that need the same.
    pub of: Arc<BTreeSet<BlockId>>,
    pub within: u8,
}

/// The states of the types some names are of, found once for each list of names: a registry may come from
/// a server that made it as large, and its types as rich, as they may be.
pub struct Kinds<'a> {
    registry: &'a BlockRegistry,
    states: BTreeMap<BlockType, Vec<BlockId>>,
    found: BTreeMap<&'a [String], Arc<BTreeSet<BlockId>>>,
}

impl<'a> Kinds<'a> {
    #[must_use]
    pub fn new(registry: &'a BlockRegistry) -> Self {
        let mut states: BTreeMap<BlockType, Vec<BlockId>> = BTreeMap::new();
        for id in registry.ids() {
            if let Some(of) = registry.block_type(id) {
                states.entry(of).or_default().push(id);
            }
        }
        Self {
            registry,
            states,
            found: BTreeMap::new(),
        }
    }

    /// The states of the types `names` are of, those `registry` has.
    pub fn of(&mut self, names: &'a [String]) -> Arc<BTreeSet<BlockId>> {
        let found = self.found.entry(names).or_insert_with(|| {
            let types = names.iter().filter_map(|name| self.registry.type_of(name));
            let states = types.filter_map(|of| self.states.get(&of));
            Arc::new(states.flatten().copied().collect())
        });
        Arc::clone(found)
    }
}

impl Neighbour {
    /// With the states it may be.
    pub(crate) fn resolved<'a>(&'a self, kinds: &mut Kinds<'a>) -> Need {
        Need {
            faces: self.side.faces(),
            of: kinds.of(&self.of),
            within: self.within,
        }
    }
}

/// Parts of a sixteenth a point is turned in: whole numbers a turn takes.
const PARTS: f32 = 64.0;

impl Particles {
    /// The effects each state of `registry` gives off, for those that give any. A block no pack here
    /// knows is not there; a need that no state of `registry` can meet never holds.
    #[must_use]
    pub fn given_off(&self, registry: &BlockRegistry) -> BTreeMap<BlockId, Vec<Given>> {
        let mut found = BTreeMap::new();
        let mut kinds = Kinds::new(registry);
        for id in registry.ids() {
            let Some(own) = self.blocks.get(file_name_of(registry, id)) else {
                continue;
            };
            let values = state_values(registry, id);
            let given: Vec<Given> = (own.given_off.iter())
                .filter(|given| meets(&given.when, &values))
                .filter_map(|given| self.given(given, &mut kinds, &values))
                .collect();
            if !given.is_empty() {
                found.insert(id, given);
            }
        }
        found
    }

    fn given<'a>(
        &self,
        given: &'a GivenOff,
        kinds: &mut Kinds<'a>,
        values: &BTreeMap<&str, &str>,
    ) -> Option<Given> {
        let point = given.point.map(|(x, y, z)| {
            // Each within a cell of the block: 32 sixteenths fit 16 bits in these parts.
            let parts = [x, y, z].map(|part| (part * PARTS) as i16);
            let [turned, _] = turn_of(values).spread([parts; 2], (16.0 * PARTS) as i16);
            turned.map(|part| f32::from(part) / PARTS / 16.0)
        });
        let needs = given.needs.iter().map(|need| need.resolved(kinds));
        Some(Given {
            effect: self.effects.get(&given.effect)?.clone(),
            per_s: given.per_s,
            faces: given.from.faces(),
            point,
            open: given.open && given.from != Side::Inside,
            needs: needs.collect(),
        })
    }

    /// What `event` of a block in state `id` starts.
    #[must_use]
    pub fn of_state(
        &self,
        registry: &BlockRegistry,
        id: BlockId,
        event: BlockEvent,
    ) -> Vec<&Arc<Effect>> {
        self.at(file_name_of(registry, id), event)
    }
}
