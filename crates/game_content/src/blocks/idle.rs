//! Components that do nothing on the block that has them: a file may be right in every rule and
//! still ask for something its own shape or facing makes impossible, and the game then shows
//! nothing. Warnings for the pack's author, never errors: the content report lists them
//! (`cargo xtask content-report`).
//!
//! Only what the code that reads the component proves is told, and only when **no** state of the
//! block gets anything from it: a block that fills its cell in one state and not in another writes
//! `holds_fluid` once, for the others.
//!
//! | Component | Does nothing when | Read by |
//! |---|---|---|
//! | `climbable`, `drag` | no body gets into its cells | `game_sim::climbs_at`, `motion_at` |
//! | `lift` | the same, and it has no `reach` | `motion_at` |
//! | `carries` | it always faces up or down | `Motion::carry`, none then |
//! | `holds_fluid` | every state is the full cube | `BlockRegistry::holds_fluid` |
//! | `sky_cap`, `dampens` | light enters by no face | `game_voxel`'s light (`LightCell::occludes`) |
//!
//! `surface` and `carries` on a block without collision are not here: a thin cover walked through
//! gives its own to the ground under it (`game_sim::surface_at`).

use std::collections::BTreeSet;
use std::fmt;

use game_voxel::{BlockId, BlockRegistry, Cell, registry::BlockType, shape::ALL_FACES};

use super::components::every_component;
use super::{Component, PackSource, parse_block_files};

/// A component that does nothing on its block ([`idle_components`]).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct IdleComponent {
    /// The block's file, as messages name it (`content/mymod/blocks/floor.ron`).
    pub file: String,
    /// Where the component starts in it (1-based); the first one, when permutations write others.
    pub line: usize,
    pub col: usize,
    /// The block (`ns:block`).
    pub block: String,
    /// The component's name, as files write it.
    pub component: &'static str,
    pub why: &'static str,
}

impl fmt::Display for IdleComponent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}:{}: `{}` does nothing on `{}`: {}",
            self.file, self.line, self.col, self.component, self.block, self.why
        )
    }
}

/// The components of the blocks of `packs` that do nothing (module doc), in the order of the files,
/// one for each component of a block. `registry` is the packs' own
/// ([`LoadedPacks::registry`](super::LoadedPacks::registry)): a file it has no block for is left
/// out, [`load_packs`](super::load_packs) having told why.
#[must_use]
pub fn idle_components<S: AsRef<str>>(
    packs: &[PackSource<'_, S>],
    registry: &BlockRegistry,
) -> Vec<IdleComponent> {
    let mut idle = Vec::new();
    for pack in packs {
        let Ok(manifest) = crate::pack::parse_manifest(pack.manifest) else {
            continue;
        };
        let (blocks, _) = parse_block_files(&manifest, pack.dir, pack.block_files);
        for block in &blocks {
            let Some(kind) = registry.type_of(&block.name) else {
                continue;
            };
            let states = States::of(registry, kind);
            let mut told = BTreeSet::new();
            for placed in every_component(block) {
                if let Some((component, why)) = states.idle(&placed.component)
                    && told.insert(component)
                {
                    idle.push(IdleComponent {
                        file: block.file.clone(),
                        line: placed.line,
                        col: placed.col,
                        block: block.name.clone(),
                        component,
                        why,
                    });
                }
            }
        }
    }
    idle
}

/// The states of one block type.
struct States<'a> {
    registry: &'a BlockRegistry,
    ids: Vec<BlockId>,
    /// Whether its neighbours choose its shape: what a state alone collides with then says nothing
    /// sure.
    shaped_by_neighbours: bool,
}

impl<'a> States<'a> {
    fn of(registry: &'a BlockRegistry, kind: BlockType) -> Self {
        Self {
            registry,
            ids: registry
                .ids()
                .filter(|&id| registry.block_type(id) == Some(kind))
                .collect(),
            shaped_by_neighbours: !registry.type_corner_shapes(kind).is_empty()
                || !registry.type_connection_shapes(kind).is_empty(),
        }
    }

    /// `component`'s name and why it does nothing in any state, if it does not.
    fn idle(&self, component: &Component) -> Option<(&'static str, &'static str)> {
        const FILLED: &str = "in every state that has it, its collision fills its cell, where no \
                              body gets";
        const DARK: &str = "it hides its six faces in every state that has it, so no light enters \
                            it (`opaque: false` lets some in)";
        let registry = self.registry;
        let (name, idle, why) = match component {
            Component::Climbable { .. } => (
                "climbable",
                self.all(|id| registry.climb(id).is_some(), |id| self.fills(id)),
                FILLED,
            ),
            Component::Drag { .. } => (
                "drag",
                self.all(|id| registry.motion(id).drag.is_some(), |id| self.fills(id)),
                FILLED,
            ),
            Component::Lift { .. } => (
                "lift",
                self.all(
                    |id| registry.motion(id).lift.is_some(),
                    |id| {
                        let reach = registry.motion(id).lift.map_or(0, |lift| lift.reach);
                        reach == 0 && self.fills(id)
                    },
                ),
                "in every state that has it, its collision fills its cell, where no body gets, and \
                 it has no `reach` to push one before it",
            ),
            Component::Carries { .. } => (
                "carries",
                self.all(|_| true, |id| registry.motion(id).carry.is_none()),
                "every state that has it turns its `direction` up or down, and a block carries \
                 sideways only",
            ),
            Component::HoldsFluid => (
                "holds_fluid",
                self.all(|_| true, |id| !registry.holds_fluid(Cell::single(id))),
                "its collision is the full cube in every state, which no fluid shares: a \
                 `fluid_changed` never comes to it and `filled` is never true",
            ),
            Component::SkyCap { .. } => (
                "sky_cap",
                self.all(|_| true, |id| registry.occluded_faces(id) == ALL_FACES),
                DARK,
            ),
            Component::Dampens { .. } => (
                "dampens",
                self.all(
                    |id| !registry.dampening(id).is_none(),
                    |id| registry.occluded_faces(id) == ALL_FACES,
                ),
                DARK,
            ),
            _ => return None,
        };
        idle.then_some((name, why))
    }

    /// Whether some state `has` it, and each that does passes `test`.
    fn all(&self, has: impl Fn(BlockId) -> bool, test: impl Fn(BlockId) -> bool) -> bool {
        let mut with = self.ids.iter().copied().filter(|&id| has(id)).peekable();
        with.peek().is_some() && with.all(test)
    }

    /// Whether what `id` collides with takes its whole cell, whatever is around it.
    fn fills(&self, id: BlockId) -> bool {
        !self.shaped_by_neighbours && self.registry.collision(id).covers_cell()
    }
}

#[cfg(test)]
mod tests;
