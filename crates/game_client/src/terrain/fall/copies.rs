//! The meshes of the blocks on their way ([`super::columns`]), kept for the next copy that looks
//! the same: a machine moves the same few blocks again and again, and its copies then cost an
//! entity each, neither meshed nor sent to the card again. What is not kept yet is meshed on the
//! `ComputeTaskPool`, together, the frame waiting for it.

use std::collections::BTreeMap;

use bevy::camera::{primitives::Aabb, visibility::NoAutoAabb};
use bevy::prelude::*;
use bevy::tasks::ComputeTaskPool;
use game_voxel::{
    BlockPos, BlockRegistry, Cell,
    appearance::{BlockAppearances, Moved, moving_phase},
    light::Light,
};

use super::columns::DropPiece;
use super::{MeshedPiece, PieceMeshes, fall_meshes};
use crate::terrain::material::TerrainMaterial;

/// The most looks of a copy kept. More are meshed again when they come back.
const MAX_KEPT: usize = 256;

/// The most cells of a copy whose meshes are kept: past what one push moves in most games, a copy
/// hardly comes twice, and its meshes would take the room of many.
const MAX_KEPT_CELLS: usize = 64;

/// A cell of a copy, from its lowest corner, with all that its look takes from where it stands.
type LookedAt = ([i32; 3], Cell, Moved, u8);

/// All that the meshes of a copy depend on, but the registry and the looks themselves.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct CopyLook {
    cells: Vec<LookedAt>,
    light: Light,
    flat: bool,
}

impl CopyLook {
    /// That of `copy`, whose lowest corner is `lowest`.
    fn of(copy: &DropPiece, lowest: BlockPos, flat: bool, looks: &BlockAppearances) -> Self {
        let cells = copy.cells.iter().map(|&(pos, cell)| {
            let parts = !looks.moving().of(cell.first).is_empty();
            let phase = if parts { moving_phase(pos) } else { 0 };
            let at = from_corner(pos, lowest);
            (at, cell, looks.moved(cell.first, pos), phase)
        });
        Self {
            cells: cells.collect(),
            light: copy.light,
            flat,
        }
    }
}

fn from_corner(pos: BlockPos, lowest: BlockPos) -> [i32; 3] {
    [pos.x - lowest.x, pos.y - lowest.y, pos.z - lowest.z]
}

fn lowest(cells: &[(BlockPos, Cell)]) -> Option<BlockPos> {
    let corners = cells.iter().map(|&(pos, _)| pos);
    corners.reduce(|a, b| BlockPos::new(a.x.min(b.x), a.y.min(b.y), a.z.min(b.z)))
}

/// One mesh of a copy, as an entity takes it. Its bounds are read before the card takes the mesh's
/// data: a mesh kept from an earlier frame no longer has them.
#[derive(Clone, Debug)]
pub(super) struct CopyMesh {
    pub mesh: (Mesh3d, MeshMaterial3d<TerrainMaterial>),
    pub bounds: Option<(Aabb, NoAutoAabb)>,
    /// Its corner, from the copy's lowest.
    corner: [i32; 3],
}

/// A copy to draw.
#[derive(Debug)]
pub(super) struct DrawnCopy {
    /// Its place in the copies asked for.
    pub number: usize,
    /// Where its corner stands, in blocks.
    pub from: Vec3,
    pub drawn: CopyMesh,
}

#[derive(Debug)]
struct Kept {
    meshes: Vec<CopyMesh>,
    /// The frame that drew it last, of those that drew copies.
    used: u64,
}

/// The meshes of the copies drawn lately. They hold the meshes: one that is forgotten goes with the
/// last copy that shows it.
#[derive(Resource, Default, Debug)]
pub(super) struct KeptCopies {
    kept: BTreeMap<CopyLook, Kept>,
    frame: u64,
}

impl KeptCopies {
    /// The registry or the looks changed: none is right any more.
    pub fn forget_all(&mut self) {
        self.kept.clear();
    }

    /// What `copies` are drawn with, a mesh each time.
    pub fn draw(
        &mut self,
        copies: &[DropPiece],
        registry: &BlockRegistry,
        flat: bool,
        pieces: &mut PieceMeshes<'_>,
    ) -> Vec<DrawnCopy> {
        self.frame += 1;
        let asked: Vec<(usize, BlockPos, CopyLook)> = copies
            .iter()
            .enumerate()
            .filter_map(|(number, copy)| {
                let lowest = lowest(&copy.cells)?;
                let look = CopyLook::of(copy, lowest, flat, pieces.looks());
                Some((number, lowest, look))
            })
            .collect();

        // Those that look the same are meshed once.
        let mut missing: BTreeMap<&CopyLook, &DropPiece> = BTreeMap::new();
        for (number, _, look) in &asked {
            if !self.kept.contains_key(look) {
                missing.extend(copies.get(*number).map(|copy| (look, copy)));
            }
        }
        if !missing.is_empty() {
            let looks = pieces.looks();
            let built = ComputeTaskPool::get().scope(|scope| {
                for &copy in missing.values() {
                    scope.spawn(async move { meshed(copy, registry, looks, flat) });
                }
            });
            // In the order they were spawned.
            for (look, (corner, meshed)) in missing.into_keys().zip(built) {
                let meshes = meshed
                    .into_iter()
                    .flat_map(|piece| {
                        let corner = from_corner(piece.origin, corner);
                        let meshes = pieces.add(piece).into_iter();
                        meshes.map(move |(mesh, bounds)| CopyMesh {
                            mesh,
                            bounds,
                            corner,
                        })
                    })
                    .collect();
                self.kept.insert(look.clone(), Kept { meshes, used: 0 });
            }
        }

        let mut drawn = Vec::new();
        for (number, lowest, look) in &asked {
            let Some(kept) = self.kept.get_mut(look) else {
                continue;
            };
            kept.used = self.frame;
            drawn.extend(kept.meshes.iter().map(|mesh| {
                let [x, y, z] = mesh.corner;
                let at = [lowest.x + x, lowest.y + y, lowest.z + z];
                DrawnCopy {
                    number: *number,
                    from: Vec3::from_array(at.map(|one| one as f32)),
                    drawn: mesh.clone(),
                }
            }));
        }
        self.trim();
        drawn
    }

    /// Keeps the small ones, [`MAX_KEPT`] at most: those drawn last.
    fn trim(&mut self) {
        self.kept
            .retain(|look, _| look.cells.len() <= MAX_KEPT_CELLS);
        while self.kept.len() > MAX_KEPT {
            let oldest = self.kept.iter().min_by_key(|(_, kept)| kept.used);
            let Some(look) = oldest.map(|(look, _)| look.clone()) else {
                return;
            };
            self.kept.remove(&look);
        }
    }
}

/// `copy` meshed, with its lowest corner.
fn meshed(
    copy: &DropPiece,
    registry: &BlockRegistry,
    looks: &BlockAppearances,
    flat: bool,
) -> (BlockPos, Vec<MeshedPiece>) {
    let pieces = fall_meshes(&copy.cells, registry, looks, copy.light, flat);
    let pieces = pieces.into_iter().map(|piece| piece.meshed(looks));
    (lowest(&copy.cells).unwrap_or_default(), pieces.collect())
}

#[cfg(test)]
mod tests;
