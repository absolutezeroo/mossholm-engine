//! The support checks a chunk owes (ADR 0038): which of its cells need a support, judged against
//! what the chunk itself holds, and which wait for a neighbour across one of its faces. Pure:
//! the server runs it off the tick when a chunk is acquired, and judges the border lists when
//! both sides of a border are known.
//!
//! What holds a block always lies across a face of its cell, its support or, for a block of
//! several cells (ADR 0056), its other parts: a chunk depends on its neighbours across its six
//! faces only, never on an edge or a corner. Only a cell's first part may need any (a `half_cell`
//! block may not `requires_support` nor have several cells, and a mixed cell holds halves only);
//! a supporter is read whole (`held_by`, both parts).

use crate::BlockId;
use crate::cell::Cell;
use crate::chunk::storage::ChunkStorage;
use crate::registry::BlockRegistry;
use crate::spatial::coords::{ChunkPos, LocalPos};
use crate::spatial::raycast::Face;

/// For every id of a registry, the faces across which something must hold its state (ADR 0034's
/// `requires_support`, turned with the state, and ADR 0056's other parts), so a chunk is filtered
/// on its palette with one lookup per entry. Built once per world registry.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct SupportNeeds {
    /// A bit per face, in [`Face::ALL`] order.
    faces: Vec<u8>,
    /// Whether any id needs one (computed once: a scan reads it first).
    any: bool,
}

impl SupportNeeds {
    #[must_use]
    pub fn of(registry: &BlockRegistry) -> Self {
        let faces: Vec<u8> = registry.ids().map(|id| registry.held_faces(id)).collect();
        let any = faces.iter().any(|&faces| faces != 0);
        Self { faces, any }
    }

    /// The faces across which something must hold `id`, a bit each ([`Face::ALL`] order); 0 for a
    /// block needing nothing, air, or an id past the table.
    #[must_use]
    pub fn faces(&self, id: BlockId) -> u8 {
        self.faces.get(usize::from(id.0)).copied().unwrap_or(0)
    }

    /// Whether no id needs anything: every scan is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        !self.any
    }
}

/// What [`scan_supports`] found in a chunk.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct SupportScan {
    /// Cells that miss something inside the chunk that must hold them: owed a break now. In index
    /// order.
    pub unsupported: Vec<LocalPos>,
    /// Per face (in [`Face::ALL`] order), the cells held across it, in the neighbour chunk:
    /// judged once that neighbour is known. In index order.
    pub borders: [Vec<LocalPos>; 6],
}

impl SupportScan {
    /// Whether it owes nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.unsupported.is_empty() && self.borders.iter().all(Vec::is_empty)
    }

    /// The border list of `face`.
    #[must_use]
    pub fn border(&self, face: Face) -> &[LocalPos] {
        self.borders
            .get(face as usize)
            .map_or(&[][..], Vec::as_slice)
    }
}

/// The support checks the chunk whose layers are `blocks` and `parts` owes (module doc): its
/// interior cells already unsupported (only when `judge_interior`: a freshly generated chunk's
/// interior is the generator's responsibility, ADR 0038) and its border lists. A chunk whose
/// palette holds no block needing a support costs at most 256 lookups; a direct chunk is read
/// whole.
#[must_use]
pub fn scan_supports(
    blocks: &ChunkStorage,
    parts: Option<&ChunkStorage>,
    needs: &SupportNeeds,
    registry: &BlockRegistry,
    judge_interior: bool,
) -> SupportScan {
    let mut scan = SupportScan::default();
    if needs.is_empty() || !blocks.may_hold(|id| needs.faces(id) != 0) {
        return scan;
    }
    // Positions are taken relative to the chunk at the origin: a neighbour cell in another
    // chunk splits into a chunk other than the origin.
    let origin = ChunkPos::new(0, 0, 0);
    for local in LocalPos::all() {
        let id = blocks.get(local);
        let faces = needs.faces(id);
        if faces == 0 {
            continue;
        }
        let mut lost = false;
        for face in Face::ALL {
            if faces & 1 << face as u8 == 0 {
                continue;
            }
            let (chunk, across) = face.neighbor(origin.block(local)).split();
            if chunk != origin {
                if let Some(list) = scan.borders.get_mut(face as usize) {
                    list.push(local);
                }
                continue;
            }
            if !judge_interior || lost {
                continue;
            }
            let supporter = Cell {
                first: blocks.get(across),
                second: parts.map_or(BlockId::AIR, |parts| parts.get(across)),
            };
            lost = !registry.held_by(id, face, supporter);
        }
        if lost {
            scan.unsupported.push(local);
        }
    }
    scan
}
