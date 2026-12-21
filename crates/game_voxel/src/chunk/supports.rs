//! The support checks a chunk owes (ADR 0038): which of its cells need a support, judged against
//! what the chunk itself holds, and which wait for a neighbour across one of its faces. Pure:
//! the server runs it off the tick when a chunk is acquired, and judges the border lists when
//! both sides of a border are known.
//!
//! A needed support always lies across one face of the dependent's cell, so a chunk depends on
//! its neighbours across its six faces only, never on an edge or a corner. Only a cell's first
//! part may need a support (a `half_cell` block may not `requires_support`, and a mixed cell
//! holds halves only); a supporter is read whole (`stands_on_cell`, both parts).

use crate::cell::Cell;
use crate::chunk::storage::{BlockId, ChunkStorage};
use crate::registry::BlockRegistry;
use crate::spatial::coords::{ChunkPos, LocalPos};
use crate::spatial::raycast::Face;

/// For every id of a registry, the face across which its state needs a support (ADR 0034's
/// `requires_support`, turned with the state), so a chunk is filtered on its palette with one
/// lookup per entry. Built once per world registry.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct SupportNeeds {
    faces: Vec<Option<Face>>,
    /// Whether any id needs a support (computed once: a scan reads it first).
    any: bool,
}

impl SupportNeeds {
    #[must_use]
    pub fn of(registry: &BlockRegistry) -> Self {
        let faces: Vec<Option<Face>> = registry
            .ids()
            .map(|id| registry.required_support(id).map(|need| need.face))
            .collect();
        let any = faces.iter().any(Option::is_some);
        Self { faces, any }
    }

    /// The face across which `id` needs a support; `None` for a block needing none, air, or an
    /// id past the table.
    #[must_use]
    pub fn face(&self, id: BlockId) -> Option<Face> {
        self.faces.get(usize::from(id.0)).copied().flatten()
    }

    /// Whether no id needs a support: every scan is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        !self.any
    }
}

/// What [`scan_supports`] found in a chunk.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct SupportScan {
    /// Cells whose support lies inside the chunk and is not there: owed a break now. In index
    /// order.
    pub unsupported: Vec<LocalPos>,
    /// Per face (in [`Face::ALL`] order), the cells whose support lies across it, in the
    /// neighbour chunk: judged once that neighbour is known. In index order.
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
    if needs.is_empty() || !blocks.may_hold(|id| needs.face(id).is_some()) {
        return scan;
    }
    // Positions are taken relative to the chunk at the origin: a neighbour cell in another
    // chunk splits into a chunk other than the origin.
    let origin = ChunkPos::new(0, 0, 0);
    for local in LocalPos::all() {
        let id = blocks.get(local);
        let Some(face) = needs.face(id) else {
            continue;
        };
        let (chunk, across) = face.neighbor(origin.block(local)).split();
        if chunk != origin {
            if let Some(list) = scan.borders.get_mut(face as usize) {
                list.push(local);
            }
            continue;
        }
        if !judge_interior {
            continue;
        }
        let supporter = Cell {
            first: blocks.get(across),
            second: parts.map_or(BlockId::AIR, |parts| parts.get(across)),
        };
        if !registry.stands_on_cell(id, supporter) {
            scan.unsupported.push(local);
        }
    }
    scan
}
