//! Where each merged face of a chunk is, and what stops it at each of its sides ([`Stop`]). A tool to see what
//! merging does and what it cannot: it finds the faces as [`mesh_greedy`] does, then meshes the chunk once more for
//! the quads of its shapes and fluids, which are given without a reason.

use super::{FaceKey, SIZE, Slices, axis_of, cell_of, each_slice, merge_slice, mesh_greedy};
use crate::BlockId;
use crate::appearance::{BlockAppearances, FaceAxes};
use crate::mesher::PaddedChunk;
use crate::registry::BlockRegistry;
use crate::spatial::face::Face;

/// What is past a side of a merged face, which did not go further.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Stop {
    /// No face in this plane: the land ends, or something covers it.
    Nothing,
    /// The chunk ends: no face goes from one to another.
    Chunk,
    /// A face with another picture, or the same one turned, joined or drawn another way.
    Look,
    /// The same picture in another tint.
    Tint,
    /// The same look, its corners darkened another way by what is around.
    Occlusion,
    /// The same look in another light.
    Light,
    /// Both of the last two.
    Shading,
    /// A face alike in everything: the two did not make a rectangle.
    Cut,
}

impl Stop {
    pub const ALL: [Self; 8] = [
        Self::Nothing,
        Self::Chunk,
        Self::Look,
        Self::Tint,
        Self::Occlusion,
        Self::Light,
        Self::Shading,
        Self::Cut,
    ];

    /// There is a face past it, which has this side too.
    const fn is_between_faces(self) -> bool {
        !matches!(self, Self::Nothing | Self::Chunk)
    }
}

/// A part of a side of a merged face, all of it stopped by the same thing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Side {
    /// The side of the face it is on.
    pub toward: Face,
    pub stop: Stop,
    /// Its two ends, from the chunk's lowest corner.
    pub ends: [[i32; 3]; 2],
    /// The block past it, where there is a face: the first of them.
    pub beyond: Option<BlockId>,
    /// The face past it tells it already: draw and count only the sides without.
    pub is_again: bool,
}

impl Side {
    /// How many blocks long it is.
    #[must_use]
    pub fn length(&self) -> u32 {
        let [from, to] = self.ends;
        from.iter().zip(to).map(|(a, b)| a.abs_diff(b)).sum()
    }
}

/// Faces of full cubes drawn as one.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MergedFace {
    /// The way it looks.
    pub face: Face,
    /// Its first cell, in the chunk, and that cell's block: others that look alike may be in it.
    pub cell: [i32; 3],
    pub block: BlockId,
    /// How many cells it has along each axis, one along its normal.
    pub span: [i32; 3],
    pub sides: Vec<Side>,
}

impl MergedFace {
    /// How many faces it is made of.
    #[must_use]
    pub fn cells(&self) -> u32 {
        self.span
            .iter()
            .map(|&along| along.unsigned_abs())
            .product()
    }

    /// Whether the face of `cell`, in the chunk, on this side of it is a part of this one.
    #[must_use]
    pub fn covers(&self, cell: [i32; 3]) -> bool {
        (0..3).all(|axis| (0..self.span[axis]).contains(&(cell[axis] - self.cell[axis])))
    }
}

/// The quads of a chunk, but for those of its free models and its moving parts.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct MergedFaces {
    /// Those of full cubes, in the order they are drawn.
    pub cubes: Vec<MergedFace>,
    /// The others, by their corners from the chunk's lowest: shapes, and the surfaces of fluids. A shape drawn
    /// away from its place is where it would be without.
    pub others: Vec<[[f32; 3]; 4]>,
}

impl MergedFaces {
    /// How many blocks of side each of [`Stop::ALL`] stops, one between two faces counted once.
    #[must_use]
    pub fn stops(&self) -> [(Stop, u64); Stop::ALL.len()] {
        let sides = || self.cubes.iter().flat_map(|face| &face.sides);
        Stop::ALL.map(|stop| {
            let of_it = sides().filter(|side| side.stop == stop && !side.is_again);
            (stop, of_it.map(|side| u64::from(side.length())).sum())
        })
    }
}

/// The merged faces of the chunk `padded` was sampled from.
#[must_use]
pub fn merged_faces(
    padded: &PaddedChunk,
    registry: &BlockRegistry,
    appearances: &BlockAppearances,
) -> MergedFaces {
    let mut cubes = Vec::new();
    each_slice(padded, registry, appearances, |axes, slice, slices| {
        let mut rows = slices.rows;
        merge_slice(&mut rows, &slices.keys, |at, size, key| {
            let cell = cell_of(axes, slice, at);
            let mut span = [1; 3];
            span[axis_of(axes.u)] = size[0];
            span[axis_of(axes.v)] = size[1];
            cubes.push(MergedFace {
                face: axes.face,
                cell,
                block: padded.get(cell),
                span,
                sides: sides(axes, slice, padded, slices, (at, size, key)),
            });
        });
    });
    // The quads of cubes are the first, in the same order.
    let mesh = mesh_greedy(padded, registry, appearances);
    let quads = mesh.positions.as_chunks::<4>().0;
    MergedFaces {
        others: quads.get(cubes.len()..).unwrap_or_default().to_vec(),
        cubes,
    }
}

/// The sides of the face of `size` cells from the cell `at` of `slice`, each cut where what stops it changes.
fn sides(
    axes: &FaceAxes,
    slice: usize,
    padded: &PaddedChunk,
    slices: &Slices,
    (at, size, key): ([usize; 2], [i32; 2], FaceKey),
) -> Vec<Side> {
    let size = size.map(|cells| cells.unsigned_abs() as usize);
    let normal = axes.face.offset();
    let plane = slice + usize::from(normal.iter().sum::<i32>() > 0);
    let mut sides: Vec<Side> = Vec::new();
    for (across, axis) in [(0, axes.u), (1, axes.v)] {
        let along = 1 - across;
        for is_high in [false, true] {
            let line = at[across] + if is_high { size[across] } else { 0 };
            // The cells past it, if the chunk has any.
            let past = if is_high {
                Some(line).filter(|&cell| cell < SIZE)
            } else {
                line.checked_sub(1)
            };
            let toward = towards(if is_high { axis } else { axis.map(|c| -c) });
            let point = |place: usize| {
                let mut uv = [0; 2];
                (uv[across], uv[along]) = (line, place);
                cell_of(axes, plane, uv)
            };
            let first = sides.len();
            for place in at[along]..at[along] + size[along] {
                let (stop, beyond) = match past {
                    None => (Stop::Chunk, None),
                    Some(past) => {
                        let mut uv = [0; 2];
                        (uv[across], uv[along]) = (past, place);
                        what_stops(slices, uv, key).map_or((Stop::Nothing, None), |stop| {
                            (stop, Some(padded.get(cell_of(axes, slice, uv))))
                        })
                    }
                };
                let end = point(place + 1);
                // The same as the part before it: one, longer.
                if let Some(last) = sides[first..].last_mut()
                    && last.stop == stop
                {
                    last.ends[1] = end;
                    continue;
                }
                sides.push(Side {
                    toward,
                    stop,
                    ends: [point(place), end],
                    beyond,
                    is_again: !is_high && stop.is_between_faces(),
                });
            }
        }
    }
    sides
}

/// What keeps the face of the cell `[u, v]` from one with `key`; `None` where there is no face.
fn what_stops(slices: &Slices, [u, v]: [usize; 2], key: FaceKey) -> Option<Stop> {
    let is_there = slices.rows[v] >> u & 1 != 0;
    is_there.then(|| key.stop(slices.keys[v * SIZE + u]))
}

fn towards(offset: [i32; 3]) -> Face {
    let mut all = Face::ALL.into_iter();
    // The axes of a face are unit ones.
    all.find(|face| face.offset() == offset)
        .unwrap_or(Face::PosY)
}
