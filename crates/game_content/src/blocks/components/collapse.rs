//! `collapse` (ADR 0045): the structure a block belongs to, and the cells its members own.

use game_voxel::registry::is_valid_name;
use serde::Deserialize;

use super::Component;
use crate::blocks::BlockEntry;

/// The most cells one collapse removes (ADR 0045): the bound of a `collapse` component's
/// `cap`; a server may lower it (`collapse_max_cells`), never raise it.
pub const MAX_COLLAPSE_CELLS: u16 = 4096;

/// The most blocks a `collapse` component's `owns` names.
pub const MAX_OWNED_BLOCKS: usize = 16;

/// The cells a `collapse` member owns (ADR 0045's ownership stamps): cells holding one of
/// `blocks` within the disc `radius` (cells with `dx² + dz² <= r² + r`) and `height` layers up
/// and down of a member whose branching radius is `around` or less (a member that is not
/// branching: always). When members fall, an owned cell stamped by a fallen member and by no
/// member left goes with them. The disc is a feature cover's (`cover_offsets`), so a pack
/// gives its members the cover its generated structures carry.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CollapseOwns {
    /// The owned blocks, full names of blocks of the pack.
    pub blocks: Vec<String>,
    /// Members of this branching radius or thinner own cells (1 to 8).
    pub around: u8,
    /// The disc's reach sideways (0 to 4).
    pub radius: u8,
    /// Its reach up and down (0 to 3).
    pub height: u8,
}

/// A block type's `collapse` component (ADR 0045), as the server reads it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CollapseRule {
    pub structure: String,
    pub cap: u16,
    pub owns: Option<CollapseOwns>,
}

/// Its `collapse` component (ADR 0045), when it has one.
pub(in crate::blocks) fn type_collapse(block: &BlockEntry) -> Option<CollapseRule> {
    block
        .components
        .iter()
        .find_map(|placed| match &placed.component {
            Component::Collapse {
                structure,
                cap,
                owns,
            } => Some(CollapseRule {
                structure: structure.clone(),
                cap: *cap,
                owns: owns.clone(),
            }),
            _ => None,
        })
}

/// What is wrong with a `collapse` component on its own (its `owns` names are checked
/// against the pack by `validate`).
pub(super) fn collapse_problems(
    structure: &str,
    cap: u16,
    owns: Option<&CollapseOwns>,
) -> Vec<String> {
    let mut problems = Vec::new();
    if !is_valid_name(structure) || structure.len() > game_voxel::registry::MAX_BLOCK_NAME_LEN {
        problems.push(format!(
            "structure `{structure}` is not a `namespace:name` id"
        ));
    }
    if !(1..=MAX_COLLAPSE_CELLS).contains(&cap) {
        problems.push(format!(
            "`cap: {cap}` is not a number of cells from 1 to {MAX_COLLAPSE_CELLS}"
        ));
    }
    if let Some(owns) = owns {
        if owns.blocks.is_empty() || owns.blocks.len() > MAX_OWNED_BLOCKS {
            problems.push(format!(
                "`owns` names {} blocks: from 1 to {MAX_OWNED_BLOCKS}",
                owns.blocks.len()
            ));
        }
        if !(1..=game_voxel::shape::MAX_BRANCH_RADIUS).contains(&owns.around) {
            problems.push(format!(
                "`around: {}` is not a radius from 1 to {}",
                owns.around,
                game_voxel::shape::MAX_BRANCH_RADIUS
            ));
        }
        if owns.radius > 4 {
            problems.push(format!("`radius: {}` is past 4", owns.radius));
        }
        if owns.height > 3 {
            problems.push(format!("`height: {}` is past 3", owns.height));
        }
    }
    problems
}
