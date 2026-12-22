//! The rules a chunk's layers keep about fluids (ADR 0047), checked where layers enter from
//! outside (a decoded chunk, a restored one, a received one): the block layers never hold a
//! fluid state, the fluid layer holds only fluid states (or air), and each fluid lies in a
//! cell that [holds fluid](BlockRegistry::holds_fluid).

use std::iter;

use crate::Cell;
use crate::chunk::storage::{BlockId, ChunkStorage};
use crate::registry::{BlockFlags, BlockRegistry};
use crate::spatial::coords::LocalPos;

/// How a chunk's layers break the fluid rules (ADR 0047).
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
pub enum FluidLayerError {
    /// The block layer or the second layer holds a fluid state.
    #[error("a block layer holds a fluid state")]
    FluidInBlockLayer,
    /// The fluid layer holds a state that is no fluid.
    #[error("the fluid layer holds a state that is no fluid")]
    NotAFluid,
    /// A fluid lies in a cell whose block cannot hold one.
    #[error("a fluid lies in a cell that cannot hold one")]
    NotHeld,
}

/// Checks a chunk's layers against the fluid rules: `blocks` and `seconds` hold no fluid
/// state, `fluids` (when present) only fluid states or air, each in a cell that holds fluid.
///
/// The palettes answer the common cases (a dry chunk, a sea over air) without reading the
/// cells; a palette entry that breaks a rule is confirmed on the cells, since a palette may
/// keep an entry no cell uses.
///
/// # Errors
///
/// The first rule broken, in the order above.
pub fn check_fluid_layers(
    registry: &BlockRegistry,
    blocks: &ChunkStorage,
    seconds: Option<&ChunkStorage>,
    fluids: Option<&ChunkStorage>,
) -> Result<(), FluidLayerError> {
    let liquid = |id: BlockId| registry.is(id, BlockFlags::LIQUID);
    for layer in iter::once(blocks).chain(seconds) {
        let maybe = layer
            .palette()
            .is_none_or(|ids| ids.iter().any(|&id| liquid(id)));
        if maybe && LocalPos::all().any(|local| liquid(layer.get(local))) {
            return Err(FluidLayerError::FluidInBlockLayer);
        }
    }
    let Some(fluids) = fluids else {
        return Ok(());
    };
    if let Some(ids) = fluids.palette() {
        let only_fluids = ids.iter().all(|&id| id == BlockId::AIR || liquid(id));
        if only_fluids && ids.iter().all(|&id| id == BlockId::AIR) {
            return Ok(());
        }
        // Every block of a single-part chunk holds fluid: any fluid may lie anywhere.
        let all_hold = seconds.is_none()
            && blocks.palette().is_some_and(|blocks| {
                blocks
                    .iter()
                    .all(|&block| registry.holds_fluid(Cell::single(block)))
            });
        if only_fluids && all_hold {
            return Ok(());
        }
    }
    for local in LocalPos::all() {
        let fluid = fluids.get(local);
        if fluid == BlockId::AIR {
            continue;
        }
        if !liquid(fluid) {
            return Err(FluidLayerError::NotAFluid);
        }
        let cell = Cell {
            first: blocks.get(local),
            second: seconds.map_or(BlockId::AIR, |layer| layer.get(local)),
        };
        if !registry.holds_fluid(cell) {
            return Err(FluidLayerError::NotHeld);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fluid::test_registry::{CUBE, FULL_HOLDER, GLOWING, PASSABLE, registry};

    fn at(x: u16, y: u16, z: u16) -> LocalPos {
        LocalPos::new(x, y, z).unwrap_or_else(|| unreachable!("in the chunk"))
    }

    /// ADR 0047's pair rule: air and a passable holder hold a fluid; a full cube, a holder
    /// whose collision is the full cube, a fluid itself and an unknown id do not; a mixed
    /// cell holds one only when both parts do.
    #[test]
    fn the_pair_rule_decides_which_cells_hold_fluid() {
        let registry = registry();
        let holds = |first, second| registry.holds_fluid(Cell { first, second });
        assert!(holds(BlockId::AIR, BlockId::AIR));
        assert!(holds(PASSABLE, BlockId::AIR));
        assert!(holds(PASSABLE, PASSABLE));
        assert!(!holds(CUBE, BlockId::AIR));
        assert!(
            !holds(FULL_HOLDER, BlockId::AIR),
            "a full collision never holds"
        );
        assert!(
            !holds(GLOWING, BlockId::AIR),
            "a fluid in a block layer holds none"
        );
        assert!(
            !holds(BlockId(9_999), BlockId::AIR),
            "an unknown id holds none"
        );
        assert!(!holds(PASSABLE, CUBE), "both parts must hold");
        // `fits_fluid`: no fluid always fits; a block is no fluid.
        assert!(registry.fits_fluid(Cell::single(CUBE), BlockId::AIR));
        assert!(registry.fits_fluid(Cell::single(PASSABLE), GLOWING));
        assert!(!registry.fits_fluid(Cell::single(CUBE), GLOWING));
        assert!(!registry.fits_fluid(Cell::single(BlockId::AIR), PASSABLE));
    }

    #[test]
    fn dry_chunks_and_seas_over_air_pass() {
        let registry = registry();
        let air = ChunkStorage::default();
        assert_eq!(check_fluid_layers(&registry, &air, None, None), Ok(()));
        let sea = ChunkStorage::Uniform(GLOWING);
        assert_eq!(
            check_fluid_layers(&registry, &air, None, Some(&sea)),
            Ok(())
        );
        // A coast: fluid over air beside a cube that holds none.
        let mut blocks = ChunkStorage::default();
        blocks.set(at(0, 0, 0), CUBE);
        let mut fluids = ChunkStorage::default();
        fluids.set(at(1, 0, 0), GLOWING);
        fluids.set(at(2, 0, 0), GLOWING);
        blocks.set(at(2, 0, 0), PASSABLE);
        assert_eq!(
            check_fluid_layers(&registry, &blocks, None, Some(&fluids)),
            Ok(())
        );
    }

    #[test]
    fn each_broken_rule_is_named() {
        let registry = registry();
        let air = ChunkStorage::default();
        let mut wet = ChunkStorage::default();
        wet.set(at(5, 6, 7), GLOWING);
        assert_eq!(
            check_fluid_layers(&registry, &wet, None, None),
            Err(FluidLayerError::FluidInBlockLayer)
        );
        assert_eq!(
            check_fluid_layers(&registry, &air, Some(&wet), None),
            Err(FluidLayerError::FluidInBlockLayer),
            "the second layer too"
        );
        let mut not_a_fluid = ChunkStorage::default();
        not_a_fluid.set(at(5, 6, 7), PASSABLE);
        assert_eq!(
            check_fluid_layers(&registry, &air, None, Some(&not_a_fluid)),
            Err(FluidLayerError::NotAFluid)
        );
        let mut cube = ChunkStorage::default();
        cube.set(at(5, 6, 7), CUBE);
        assert_eq!(
            check_fluid_layers(&registry, &cube, None, Some(&wet)),
            Err(FluidLayerError::NotHeld)
        );
    }

    /// A palette entry no cell uses (left by a `set` before `compact`) breaks no rule.
    #[test]
    fn an_unused_palette_entry_is_confirmed_on_the_cells() {
        let registry = registry();
        let mut blocks = ChunkStorage::default();
        blocks.set(at(1, 1, 1), GLOWING);
        blocks.set(at(1, 1, 1), BlockId::AIR);
        blocks.set(at(2, 2, 2), CUBE);
        assert!(blocks.palette().is_some_and(|ids| ids.contains(&GLOWING)));
        assert_eq!(check_fluid_layers(&registry, &blocks, None, None), Ok(()));
    }
}
