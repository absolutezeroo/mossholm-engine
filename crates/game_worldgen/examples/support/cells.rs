//! What a cell of a cut through the land shows, and its colour: the cuts of `worldmap` and that of Atlas.

use game_voxel::{BlockId, BlockPos, BlockRegistry};
use game_worldgen::Generated;

pub const WATER: [u8; 3] = [52, 110, 190];
pub const SKY: [u8; 3] = [200, 225, 250];
/// A block without a colour.
pub const MISSING: [u8; 3] = [255, 0, 255];
const CAVE: [u8; 3] = [24, 20, 30];
const OUTSIDE: [u8; 3] = [40, 40, 40];

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Seen {
    /// Above or below the world's height, or past its sides.
    Outside,
    /// A block, or the fluid that fills the cell.
    Block(BlockId),
    /// Air below its column's top.
    Cave,
    /// Air over the land and under the sea level: a land whose sea has no fluid.
    Sea,
    Sky,
}

/// The cell at `pos`, `generated` being its chunk. `top`: the top of its column, asked only for air.
pub fn seen(
    generated: &Generated,
    pos: BlockPos,
    top: impl FnOnce() -> i32,
    sea_level: i32,
) -> Seen {
    let (_, local) = pos.split();
    let block = generated.blocks.get(local);
    let fluid = generated.fluids.as_ref().map(|fluids| fluids.get(local));
    if !pos.is_in_world() {
        Seen::Outside
    } else if let Some(fluid) = fluid.filter(|&fluid| fluid != BlockId::AIR) {
        Seen::Block(fluid)
    } else if block != BlockId::AIR {
        Seen::Block(block)
    } else if pos.y < top() {
        Seen::Cave
    } else if pos.y <= sea_level {
        Seen::Sea
    } else {
        Seen::Sky
    }
}

pub fn color(seen: Seen, registry: &BlockRegistry) -> [u8; 3] {
    match seen {
        Seen::Outside => OUTSIDE,
        Seen::Block(block) => registry.color(block).unwrap_or(MISSING),
        Seen::Cave => CAVE,
        Seen::Sea => WATER,
        Seen::Sky => SKY,
    }
}

#[cfg(test)]
mod tests {
    use game_voxel::ChunkStorage;

    use super::*;

    #[test]
    fn a_cell_is_told_by_what_fills_it_then_by_where_it_is() {
        let of = |block: u16, fluid: Option<u16>| Generated {
            blocks: ChunkStorage::Uniform(BlockId(block)),
            fluids: fluid.map(|fluid| ChunkStorage::Uniform(BlockId(fluid))),
        };
        // The land's top is at 10, the sea at 20.
        let told =
            |generated: &Generated, y: i32| seen(generated, BlockPos::new(-1, y, 40), || 10, 20);
        assert_eq!(told(&of(3, None), 30), Seen::Block(BlockId(3)));
        // A block that shares its cell with a fluid is under it.
        assert_eq!(told(&of(3, Some(4)), 15), Seen::Block(BlockId(4)));
        let air = of(0, Some(0));
        assert_eq!(told(&air, 9), Seen::Cave);
        assert_eq!(told(&air, 20), Seen::Sea);
        assert_eq!(told(&air, 21), Seen::Sky);
        assert_eq!(told(&of(3, None), 100_000), Seen::Outside);
    }
}
