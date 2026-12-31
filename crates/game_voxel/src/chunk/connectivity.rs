//! Which faces of a chunk see each other through its cells: cave culling (roadmap P8, caves
//! step C5 of `docs/specs/caves.md`; Tommaso Checchi's "Advanced Cave Culling", 2014). A cell
//! blocks sight when it hides all six of its faces (an opaque cube, or a mixed cell whose parts
//! do together); any other cell lets sight through. Two faces of the chunk are connected when
//! one region of see-through cells touches both. Fifteen bits a chunk, one per pair of faces:
//! the client walks them from the camera's chunk and skips the chunks no sight line reaches.

use crate::BlockId;
use crate::cell::Cell;
use crate::chunk::storage::ChunkStorage;
use crate::registry::BlockRegistry;
use crate::shape::ALL_FACES;
use crate::spatial::coords::{CHUNK_SIZE, CHUNK_VOLUME, LocalPos};
use crate::spatial::raycast::Face;

/// The pairs of a chunk's faces that see each other through it, one bit per unordered pair.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct FaceConnectivity(u16);

/// The bit of each unordered pair of faces, by `Face` index: 15 pairs.
const fn pair_bit(a: usize, b: usize) -> u16 {
    let (low, high) = if a < b { (a, b) } else { (b, a) };
    // Pairs before row `low`: 5 + 4 + ... ; then the offset in the row.
    let before = low * (11 - low) / 2;
    1 << (before + high - low - 1)
}

impl FaceConnectivity {
    /// Every face sees every other (a chunk of air).
    pub const ALL: Self = Self(0x7FFF);
    /// No face sees another (a chunk of opaque full blocks).
    pub const NONE: Self = Self(0);

    /// Whether sight entering through face `a` can leave through face `b` (a face always
    /// "connects" to itself).
    #[must_use]
    pub fn connects(self, a: Face, b: Face) -> bool {
        a == b || self.0 & pair_bit(a as usize, b as usize) != 0
    }

    /// The fifteen bits.
    #[must_use]
    pub const fn bits(self) -> u16 {
        self.0
    }

    /// From fifteen bits (the sixteenth ignored).
    #[must_use]
    pub const fn from_bits(bits: u16) -> Self {
        Self(bits & 0x7FFF)
    }

    /// Every pair of the faces in `faces` (bit `Face as usize` set) connected.
    fn joining(faces: u8) -> Self {
        let mut bits = 0;
        for a in 0..6 {
            for b in a + 1..6 {
                if faces & (1 << a) != 0 && faces & (1 << b) != 0 {
                    bits |= pair_bit(a, b);
                }
            }
        }
        Self(bits)
    }
}

/// Whether `cell` lets sight through: it does not hide all six of its faces.
fn see_through(registry: &BlockRegistry, cell: Cell) -> bool {
    registry.cell_occluded_faces(cell) != ALL_FACES
}

/// The faces of chunk `blocks` (with its second layer `seconds`, mixed cells read whole) that
/// see each other through it. A palette that is all see-through or all blocking answers at
/// once; otherwise a flood over the see-through cells, region by region.
#[must_use]
pub fn face_connectivity(
    blocks: &ChunkStorage,
    seconds: Option<&ChunkStorage>,
    registry: &BlockRegistry,
) -> FaceConnectivity {
    if seconds.is_none()
        && let Some(ids) = blocks.palette()
    {
        let open: Vec<bool> = ids
            .iter()
            .map(|&id| see_through(registry, Cell::single(id)))
            .collect();
        if open.iter().all(|&o| o) {
            return FaceConnectivity::ALL;
        }
        if open.iter().all(|&o| !o) {
            return FaceConnectivity::NONE;
        }
    }
    let open: Vec<bool> = (0..CHUNK_VOLUME)
        .map(|i| {
            let local = LocalPos::from_index(i as u16).unwrap_or_default();
            let cell = Cell {
                first: blocks.get(local),
                second: seconds.map_or(BlockId::AIR, |s| s.get(local)),
            };
            see_through(registry, cell)
        })
        .collect();
    flood(&open)
}

/// The connectivity of the cells `open` marks see-through (index `x + 32 z + 1024 y`).
fn flood(open: &[bool]) -> FaceConnectivity {
    let side = CHUNK_SIZE as usize;
    let mut seen = vec![false; open.len()];
    let mut stack = Vec::new();
    let mut bits = 0;
    for start in 0..open.len() {
        if seen[start] || !open[start] {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let mut faces = 0_u8;
        while let Some(i) = stack.pop() {
            let (x, z, y) = (i % side, i / side % side, i / (side * side));
            let mut visit = |next: usize, stack: &mut Vec<usize>| {
                if open[next] && !seen[next] {
                    seen[next] = true;
                    stack.push(next);
                }
            };
            for (at_edge, face) in [
                (x == 0, Face::NegX),
                (x == side - 1, Face::PosX),
                (y == 0, Face::NegY),
                (y == side - 1, Face::PosY),
                (z == 0, Face::NegZ),
                (z == side - 1, Face::PosZ),
            ] {
                if at_edge {
                    faces |= 1 << face as u8;
                }
            }
            if x > 0 {
                visit(i - 1, &mut stack);
            }
            if x < side - 1 {
                visit(i + 1, &mut stack);
            }
            if z > 0 {
                visit(i - side, &mut stack);
            }
            if z < side - 1 {
                visit(i + side, &mut stack);
            }
            if y > 0 {
                visit(i - side * side, &mut stack);
            }
            if y < side - 1 {
                visit(i + side * side, &mut stack);
            }
        }
        bits |= FaceConnectivity::joining(faces).0;
        if bits == FaceConnectivity::ALL.0 {
            break;
        }
    }
    FaceConnectivity(bits)
}

#[cfg(test)]
mod tests;
