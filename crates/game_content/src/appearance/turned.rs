//! What a state makes of its file's look: its turn, its offset, its lying and its part variants.

use std::collections::BTreeMap;

use game_voxel::{
    BlockFlags, BlockId, BlockRegistry, Face,
    appearance::{BlockAppearance, FaceFlags, LyingAppearances, Offset, VariantAppearances},
    shape::{CONNECTION_VARIANTS, CellTurn},
};

use super::pack::Drawn;

/// The name of the appearance file that draws `id`: its block type's (one file for every state
/// of a block), else its own (an untyped registry, a placeholder).
pub(crate) fn file_name_of(registry: &BlockRegistry, id: BlockId) -> &str {
    registry
        .block_type(id)
        .and_then(|block| registry.type_name(block))
        .or_else(|| registry.name(id))
        .unwrap_or_default()
}

/// `base` (a file's appearance, drawn as the block's default orientation, `facing=north` and
/// `axis=y`) turned to the orientation of state `id` with the turn its shapes take (ADR 0034
/// decision 4: a texture never turns without its shape, the audit's T1):
/// each world face shows the face of `base` the state's turn brings there (`half=top` swaps
/// the top and the bottom), its image turned by the quarter turns that keep it on the
/// rotation (`facing`, `axis`): a lying log's side grain follows its axis, a block's front
/// goes where it faces, the top of a turned block turns with it. A flip turns no image (an image
/// cannot be mirrored): an upside-down block's sides stay upright, as Minecraft's `uvlock`.
pub(super) fn oriented(
    registry: &BlockRegistry,
    id: BlockId,
    base: BlockAppearance,
) -> BlockAppearance {
    let values = state_values(registry, id);
    base.turned(
        crate::blocks::turn_of(&values),
        crate::blocks::orientation_of(&values),
    )
}

/// The sixteenths of a turn each state's look makes past the quarter turns of its shapes
/// (`rotation`), whatever its file says: 0 where the look must stay as they are
/// ([`Offset::suits`]: a server's block may be anything).
pub(super) fn fine_turns(registry: &BlockRegistry) -> Vec<i8> {
    registry
        .ids()
        .map(|id| {
            if Offset::suits(registry, id) {
                crate::blocks::fine_turn_of(&state_values(registry, id))
            } else {
                0
            }
        })
        .collect()
}

/// Whether the look of `id` may have an `offset`: one that also turns finely has none, since the
/// client draws a look away from its place one way or the other. The parts of a block of several
/// cells (ADR 0056) move together or not at all: those of one column, by an offset for the column.
pub(super) fn takes_offset(registry: &BlockRegistry, id: BlockId, offset: Offset) -> bool {
    let whole = registry
        .block_type(id)
        .and_then(|block| registry.type_multi_cell(block))
        .is_none_or(|parts| {
            let above = |&[x, _, z]: &[i8; 3]| x == 0 && z == 0;
            offset.column && parts.cells.iter().all(above)
        });
    whole && Offset::suits(registry, id) && !state_values(registry, id).contains_key("rotation")
}

/// Whether the look of `id` may be `translucent`: what hides its neighbours' faces would show the
/// hole behind it, one with holes says so with its `render`, and a fluid has a look of its own.
pub(super) fn takes_translucent(registry: &BlockRegistry, id: BlockId) -> bool {
    let otherwise = [BlockFlags::OPAQUE, BlockFlags::CUTOUT, BlockFlags::LIQUID];
    !otherwise.into_iter().any(|flag| registry.is(id, flag)) && registry.occluded_faces(id) == 0
}

/// Whether the holes of `id` may be closed from afar (`filled_afar`): it has some, and fills its
/// cell once they are.
pub(super) fn takes_filled_afar(registry: &BlockRegistry, id: BlockId) -> bool {
    registry.is(id, BlockFlags::CUTOUT) && registry.selection(id).is_full()
}

/// The looks of branching state `id` lying along x and along z (ADR 0022
/// amendment of 2026-12-21): its own look turned as a block's `axis` turns it (`axis=x`,
/// `axis=z`), so the mesher draws each box of a branch with its look along the box's long
/// axis. `None` for any other state.
pub(super) fn lying_looks(
    registry: &BlockRegistry,
    id: BlockId,
    own: BlockAppearance,
) -> Option<Box<LyingAppearances>> {
    registry.branch(id)?;
    Some(Box::new([
        own.turned(CellTurn::UP_TO_X, CellTurn::UP_TO_X),
        own.turned(CellTurn::UP_TO_Z, CellTurn::UP_TO_Z),
    ]))
}

/// The look of each connected variant of state `id` when its file has `parts` and its block is
/// a tapered stack (it connects vertically): each variant's part ([`tapered_part`], the rule
/// its shapes follow) turned as the state's own look is, and a hanging one's side images half a
/// turn more (parts are painted standing, tip up, as their boxes are). `None` otherwise: a
/// server's registry may lack the tapered block a local file draws, which then keeps its whole
/// look.
///
/// [`tapered_part`]: crate::blocks::tapered_part
pub(super) fn part_variants(
    registry: &BlockRegistry,
    id: BlockId,
    look: &Drawn,
) -> Option<Box<VariantAppearances>> {
    let parts = look.parts?;
    let block = registry.block_type(id)?;
    if !registry.type_connects_vertically(block) {
        return None;
    }
    let flipped = crate::blocks::is_flipped(&state_values(registry, id));
    let turned = parts.map(|part| {
        let mut turned = oriented(registry, id, part);
        if flipped {
            // A hanging tapered stack's side images turn half a turn with it, so the tip painted
            // pointing up points down: unlike other flipped blocks (`oriented`, `uvlock`),
            // a part's image belongs to its shape. Half a turn, never a mirror.
            for face in [Face::NegX, Face::PosX, Face::NegZ, Face::PosZ] {
                if let Some(slot) = turned.faces.get_mut(face as usize) {
                    slot.flags = slot
                        .flags
                        .with_quarter_turns(slot.flags.quarter_turns() + 2);
                }
            }
        }
        turned
    });
    let variants: [BlockAppearance; CONNECTION_VARIANTS] = std::array::from_fn(|mask| {
        turned
            .get(crate::blocks::tapered_part(mask, flipped))
            .copied()
            .unwrap_or(look.whole)
    });
    Some(Box::new(variants))
}

/// The property values of state `id` by name (none for an untyped block).
pub(crate) fn state_values(registry: &BlockRegistry, id: BlockId) -> BTreeMap<&str, &str> {
    registry
        .block_type(id)
        .map(|block| {
            registry
                .properties(block)
                .iter()
                .filter_map(|property| {
                    let value = registry
                        .property_id(block, &property.name)
                        .and_then(|property| registry.value_name(id, property))?;
                    Some((property.name.as_str(), value))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The missing texture on every face, tinted by `color` (a block's map colour), so a block
/// the client has no file for is still told apart from its neighbours.
pub(super) fn missing_tinted(color: [u8; 3]) -> BlockAppearance {
    let mut appearance = BlockAppearance::MISSING;
    for face in &mut appearance.faces {
        face.flags = face.flags.union(FaceFlags::TINTED);
    }
    appearance.tint = color;
    appearance
}
