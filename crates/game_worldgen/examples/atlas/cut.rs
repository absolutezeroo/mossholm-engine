//! A cut through the land: the cells of one chunk on an upright plane.

use std::collections::BTreeMap;

use game_voxel::{BlockPos, BlockRegistry, CHUNK_SIZE, LocalPos};
use game_worldgen::WorldGenerator;

use super::cells::{Seen, color, seen};

/// The plane a cut is on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Plane {
    /// West to east, one `z`.
    AlongX,
    /// North to south, one `x`.
    AlongZ,
}

/// The cells of the chunk of `at` on the `plane` through `at`: how many things are seen there (u16), for each its
/// colour (3 bytes) and its name (u16 length, UTF-8), then for each cell which one (u16), from the top row down.
pub(super) fn cut(
    world: &WorldGenerator,
    registry: &BlockRegistry,
    sea_level: i32,
    (at, plane): (BlockPos, Plane),
    out: &mut Vec<u8>,
) -> Result<(), std::num::TryFromIntError> {
    let (chunk, _) = at.split();
    let corner = chunk.block(LocalPos::default());
    let generated = world.generate(chunk);
    let mut things: BTreeMap<Seen, u16> = BTreeMap::new();
    let mut cells = Vec::new();
    for up in (0..CHUNK_SIZE).rev() {
        for along in 0..CHUNK_SIZE {
            let y = corner.y + up;
            let pos = match plane {
                Plane::AlongX => BlockPos::new(corner.x + along, y, at.z),
                Plane::AlongZ => BlockPos::new(at.x, y, corner.z + along),
            };
            let top = || world.column(pos.x, pos.z).height;
            let next = u16::try_from(things.len())?;
            let thing = things
                .entry(seen(&generated, pos, top, sea_level))
                .or_insert(next);
            cells.extend(thing.to_le_bytes());
        }
    }
    let mut things: Vec<(Seen, u16)> = things.into_iter().collect();
    things.sort_unstable_by_key(|&(_, index)| index);
    out.extend(u16::try_from(things.len())?.to_le_bytes());
    for (thing, _) in things {
        let name = match thing {
            Seen::Outside => "outside the world",
            Seen::Block(block) => registry.name(block).unwrap_or("?"),
            Seen::Cave => "cave",
            Seen::Sea => "sea",
            Seen::Sky => "sky",
        };
        out.extend(color(thing, registry));
        out.extend(u16::try_from(name.len())?.to_le_bytes());
        out.extend(name.as_bytes());
    }
    out.extend(cells);
    Ok(())
}
