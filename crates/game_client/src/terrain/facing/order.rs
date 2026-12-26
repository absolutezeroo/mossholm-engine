//! The indices of a chunk's mesh, put so that the faces one eye can see follow one another.
//!
//! An eye past a chunk along an axis sees none of the faces that look the other way: three of the
//! six directions at most, but the card draws one run of indices a mesh. So the faces are grouped
//! by direction, and some groups stand twice ([`ORDER`]): whichever side the eye is on, a run
//! holds the directions it can see and few others. Only indices are given twice, 12 bytes a face
//! where its vertices are 48.

use std::ops::Range;

use crate::terrain::vertex::POSITION_BITS;

/// What is drawn from everywhere: a face that is no flat side along an axis (a slope, a fluid's
/// top that runs), and one the shader moves from its place.
const ALWAYS: usize = 6;

/// The groups in the order they are drawn, a direction by its number (`Face`'s: west, east, down,
/// up, north, south). The sides go once round, so any two neighbouring ones are side by side, the
/// tops and bottoms between them; a bottom comes first, to be left out where it begins the run.
const ORDER: [usize; 11] = [1, 2, ALWAYS, 3, 5, 0, 2, ALWAYS, 3, 4, 1];

/// Directions of faces, a bit each, by number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen(u8);

impl Seen {
    /// The directions in which a face of the chunk `chunk` can look at an eye, the eyes being in
    /// chunks from `low` to `high` along each axis. In the chunk's own slice, both ways.
    pub fn of(low: [i32; 3], high: [i32; 3], chunk: [i32; 3]) -> Self {
        let mut bits = 0;
        for axis in 0..3 {
            bits |= u8::from(low[axis] <= chunk[axis]) << (2 * axis);
            bits |= u8::from(high[axis] >= chunk[axis]) << (2 * axis + 1);
        }
        Self(bits)
    }

    const fn has(self, group: usize) -> bool {
        group == ALWAYS || self.0 >> group & 1 == 1
    }
}

/// Where each group of [`ORDER`] ends among a mesh's indices.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Runs {
    ends: [u32; ORDER.len()],
}

impl Runs {
    /// How many indices the mesh has.
    pub const fn total(&self) -> u32 {
        self.ends[ORDER.len() - 1]
    }

    /// The shortest run of indices that holds every face of the directions `seen`.
    pub fn shown(&self, seen: Seen) -> Range<u32> {
        let start_of = |at: usize| if at == 0 { 0 } else { self.ends[at - 1] };
        // By group: seen from here, and with a face at all.
        let mut wanted = 0_u8;
        for (at, &group) in ORDER.iter().enumerate() {
            if seen.has(group) && start_of(at) < self.ends[at] {
                wanted |= 1 << group;
            }
        }
        if wanted == 0 {
            return 0..0;
        }
        let mut best = 0..self.total();
        for from in 0..ORDER.len() {
            let mut held = 0;
            for (at, &group) in ORDER.iter().enumerate().skip(from) {
                held |= 1 << group;
                if held & wanted == wanted {
                    let run = start_of(from)..self.ends[at];
                    if run.len() < best.len() {
                        best = run;
                    }
                    break;
                }
            }
        }
        best
    }
}

/// The group of the face whose corners are the packed `corners`: its direction, for a flat side.
fn group_of(corners: [[u32; 3]; 4]) -> usize {
    let face = (corners[0][1] & 7) as usize;
    // Past the six directions: moved by the shader, or running.
    if face >= ALWAYS {
        return ALWAYS;
    }
    let along = |corner: [u32; 3]| {
        let shift = POSITION_BITS * (face as u32 / 2);
        corner[0] >> shift & ((1 << POSITION_BITS) - 1)
    };
    let flat = corners
        .iter()
        .all(|&corner| along(corner) == along(corners[0]));
    if flat { face } else { ALWAYS }
}

/// `indices` in [`ORDER`], six a face, whose four corners follow one another in the packed
/// `vertices`. In a group the faces keep their order.
pub fn arrange(indices: &[u32], vertices: &[[u32; 3]]) -> (Vec<u32>, Runs) {
    let (corners, _) = vertices.as_chunks::<4>();
    let (faces, _) = indices.as_chunks::<6>();
    let mut groups: [Vec<[u32; 6]>; ALWAYS + 1] = Default::default();
    for face in faces {
        let group = corners
            .get(face[0] as usize / 4)
            .map_or(ALWAYS, |&corners| group_of(corners));
        groups[group].push(*face);
    }
    let count: usize = ORDER.iter().map(|&group| groups[group].len()).sum();
    let mut arranged = Vec::with_capacity(6 * count);
    let mut runs = Runs::default();
    for (end, &group) in runs.ends.iter_mut().zip(&ORDER) {
        arranged.extend_from_slice(groups[group].as_flattened());
        // A mesh has far less than 2³² indices.
        *end = arranged.len() as u32;
    }
    (arranged, runs)
}

#[cfg(test)]
mod tests;
