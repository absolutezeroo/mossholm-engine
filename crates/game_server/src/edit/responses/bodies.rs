//! What players touch of the blocks that answer their steps (step K21): the blocks their feet rest
//! on, and those whose outline they are in, compared with the tick before. Looked at only when some
//! block of the content answers a step; a few cells for each player.

use std::collections::{BTreeMap, BTreeSet};

use game_protocol::PlayerId;
use game_sim::{RISE, VoxelWorld, collision_in, rising_cells, selection_in};
use game_voxel::{Aabb, BlockPos, BlockRegistry, Shape, SubBlockPos};

use super::{Event, ResponseRules, first_part};

/// How far under its feet a player rests on something, in simulation units: a 256th of a block.
const FEET: i32 = 16;

/// How a player touches a block.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Contact {
    /// Its feet rest on it.
    On,
    /// It is in its outline.
    Within,
}

/// Both at once: what a player touches of one block.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(in crate::edit) struct Touch {
    on: bool,
    within: bool,
}

impl Touch {
    pub(in crate::edit) const fn any(self) -> bool {
        self.on || self.within
    }
}

/// What each player touches, of the blocks that answer it, each known by the cell of its first part:
/// from one cell of a block to another is no step. Never an empty entry.
#[derive(Default, Debug)]
pub(super) struct Steps(BTreeMap<PlayerId, BTreeSet<(BlockPos, Contact)>>);

impl Steps {
    /// The `players` are where they are now: what happened to the blocks they came to touch or left,
    /// a player gone having left all it touched.
    pub(super) fn follow(
        &mut self,
        rules: &ResponseRules,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        players: &[(PlayerId, Aabb)],
    ) -> Vec<(BlockPos, Event)> {
        let now = players
            .iter()
            .map(|&(player, body)| (player, touched(rules, world, registry, body)))
            .filter(|(_, touched)| !touched.is_empty())
            .collect();
        let before = std::mem::replace(&mut self.0, now);
        let mut events = Vec::new();
        for (player, touched) in &self.0 {
            let old = before.get(player);
            let came = touched
                .iter()
                .filter(|contact| old.is_none_or(|old| !old.contains(*contact)));
            events.extend(came.map(|&(at, contact)| match contact {
                Contact::On => (at, Event::SteppedOn),
                Contact::Within => (at, Event::Entered),
            }));
        }
        for (player, touched) in &before {
            let new = self.0.get(player);
            let went = touched
                .iter()
                .filter(|contact| new.is_none_or(|new| !new.contains(*contact)));
            events.extend(went.map(|&(at, contact)| match contact {
                Contact::On => (at, Event::SteppedOff),
                Contact::Within => (at, Event::Left),
            }));
        }
        events
    }
}

/// What is right under the feet of `body`.
const fn feet(body: Aabb) -> Aabb {
    Aabb {
        min: SubBlockPos::new(body.min.x, body.min.y.saturating_sub(FEET), body.min.z),
        max: SubBlockPos::new(body.max.x, body.min.y, body.max.z),
    }
}

/// What `body` touches of the blocks that answer a step. One whose first part is not loaded is not
/// felt before it is.
fn touched(
    rules: &ResponseRules,
    world: &VoxelWorld,
    registry: &BlockRegistry,
    body: Aabb,
) -> BTreeSet<(BlockPos, Contact)> {
    let feet = feet(body);
    let mut touched = BTreeSet::new();
    for at in body.cells().chain(feet.cells()).chain(rising_cells(feet)) {
        let Some(cell) = world.cell(at).filter(|&cell| rules.feels(cell)) else {
            continue;
        };
        let (first, _) = first_part(registry, cell.first, at);
        if world.cell(first).is_none() {
            continue;
        }
        let Touch { on, within } = touches(world, registry, body, at);
        touched.extend(on.then_some((first, Contact::On)));
        touched.extend(within.then_some((first, Contact::Within)));
    }
    touched
}

/// How `body` touches the block at `pos`.
pub(in crate::edit) fn touches(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    body: Aabb,
    pos: BlockPos,
) -> Touch {
    if !pos.is_in_world() {
        return Touch::default();
    }
    let feet = feet(body);
    let cell = Aabb::block(pos);
    // Most bodies are nowhere near: nothing of the world is read for them.
    let near = Aabb {
        max: SubBlockPos::new(cell.max.x, cell.max.y + RISE, cell.max.z),
        ..cell
    };
    let reach = Aabb {
        min: feet.min,
        ..body
    };
    if !near.overlaps(reach) {
        return Touch::default();
    }
    let Some(block) = world.block(pos) else {
        return Touch::default();
    };
    let meets = |shape: &Shape, body: Aabb| {
        if shape.is_full() {
            cell.overlaps(body)
        } else {
            let mut boxes = shape.boxes().iter();
            boxes.any(|one| one.aabb_in(pos).overlaps(body))
        }
    };
    Touch {
        on: meets(&collision_in(world, registry, block, pos), feet),
        within: meets(&selection_in(world, registry, block, pos), body),
    }
}
